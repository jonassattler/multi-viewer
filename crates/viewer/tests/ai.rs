//! The AI chat, with a server that says what it was given to say: what is asked of it, what the
//! tools do, what the user is asked, and what is kept.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use llm::fake::{Answer, Fake};
use llm::Api;
use multi_viewer::ai::chat::{Entry, Stage};
use multi_viewer::ai::settings::{Key, Server};
use multi_viewer::ai::{store, Act, AiSettings, Link};
use multi_viewer::app::{Action, App, SeriesData};
use multi_viewer::channels::{By, Dimension};
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::geo::{guess::guess, Kind};
use multi_viewer::i18n::{Decimal, Lang, Pick};
use multi_viewer::layout::GroupMode;
use multi_viewer::names::Named;
use multi_viewer::post::{self, MadeOf, PostSettings, Span};
use multi_viewer::settings::Settings;
use multi_viewer::tab::Tab;
use serde_json::{json, Value};
use tsmodel::SeriesId;

/// What the question for the name of a chat has in it.
const ASKS_NAME: &str = "This is from the viewer";

struct Rig {
    ctx: egui::Context,
    app: App,
    folder: PathBuf,
    fake: Fake,
    api: Api,
    time: f64,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Rig {
    /// The app with the chat open and connected, and with nothing of the person's at this computer.
    fn new(name: &str, api: Api) -> Rig {
        let mut rig = Rig::unconnected(name, api);
        let address = rig.fake.connection(api).address;
        let server =
            Some(Server { api, address, key: Key::Settings("key".into()), ..Server::default() });
        let ai = AiSettings { server, model: "fake".into(), ..rig.app.settings.ai.clone() };
        rig.app.set_settings(Settings { ai, ..rig.app.settings.clone() });
        rig.settle();
        assert_eq!(rig.app.ai.link, Link::Ready);
        rig
    }

    fn unconnected(name: &str, api: Api) -> Rig {
        let folder = format!("multi-viewer ai {name} {api:?} {}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut app = App::new();
        app.tree.view.open(By::One(Dimension::File));
        let python = std::env::var("MULTI_VIEWER_PYTHON").unwrap_or_default();
        let post = PostSettings {
            python,
            folder: folder.join("scripts").display().to_string(),
            ..Default::default()
        };
        let ai =
            AiSettings { folder: folder.join("llm").display().to_string(), ..Default::default() };
        app.set_settings(Settings { post, ai, chat_open: true, ..Settings::default() });
        let fake = Fake::new().unwrap();
        // A chat is called by how it begins, unless a test says what the model calls it.
        fake.aside(ASKS_NAME, Answer::error(500, "no name comes to mind"));
        let mut rig = Rig { ctx: egui::Context::default(), app, folder, fake, api, time: 0.0 };
        rig.settle();
        rig
    }

    fn frame_with(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
            time: Some(self.time),
            focused: true,
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }

    /// Frames until there is nothing to wait for but the user, some times in a row.
    fn settle(&mut self) {
        let start = Instant::now();
        let mut idle = 0;
        while idle < 4 {
            self.frame_with(Vec::new());
            let app = &self.app;
            let busy = app.jobs.busy() > 0
                || app.ai.busy()
                || app.post.busy()
                || app.files.iter().any(|f| matches!(f.status, Status::Opening | Status::Loading))
                || app.data.values().any(|d| matches!(d, SeriesData::Loading))
                || app.pane.building();
            idle = if busy { 0 } else { idle + 1 };
            assert!(start.elapsed() < Duration::from_secs(60), "{:?}", app.ai.link);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn open(&mut self, name: &str) -> FileId {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated");
        let id = self.app.open(data.join(name));
        self.settle();
        id
    }

    fn find(&self, file: FileId, name: &str) -> SeriesKey {
        let ds = self.app.dataset(file).unwrap();
        let s = ds.series.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no {name}"));
        SeriesKey { file, series: s.id }
    }

    /// What the model answers next, in this order.
    fn model(&self, replies: &[(&str, &[(&str, Value)])]) {
        self.fake.answers(replies.iter().map(|(text, calls)| Answer::reply(self.api, text, calls)));
    }

    fn say(&mut self, text: &str) {
        self.app.ai.input = text.to_owned();
        self.act(Act::Say);
    }

    fn act(&mut self, act: Act) {
        self.app.ai.act(act);
        self.settle();
    }

    fn click(&mut self, at: Pos2) {
        self.frame_with(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let modifiers = Modifiers::NONE;
            let button = PointerButton::Primary;
            self.frame_with(vec![Event::PointerButton { pos: at, button, pressed, modifiers }]);
        }
        self.settle();
    }

    fn entries(&self) -> &[Entry] {
        self.app.ai.chat.as_ref().map_or(&[], |c| &c.entries)
    }

    /// The tools that were called, how that went and what they returned.
    fn did(&self) -> Vec<(&str, Stage, &str)> {
        let did = self.entries().iter().filter_map(|e| match e {
            Entry::Did(did) => Some((did.tool.as_str(), did.stage, did.returned.as_str())),
            _ => None,
        });
        did.collect()
    }

    /// Have the model call a tool, and what that returned.
    fn call(&mut self, tool: &str, input: Value) -> Result<Value, String> {
        self.model(&[("", &[(tool, input)]), ("Done.", &[])]);
        self.say("Go");
        self.returned()
    }

    fn returned(&self) -> Result<Value, String> {
        let (_, stage, text) = *self.did().last().expect("a call");
        match stage {
            Stage::Done => Ok(serde_json::from_str(text).unwrap_or_else(|_| json!(text))),
            _ => Err(format!("{stage:?}: {text}")),
        }
    }

    /// What the model calls every chat that it is asked to name from now on, and how long it takes
    /// for each piece of that.
    fn names(&self, name: &str, pause: Duration) {
        let answer = Answer::reply(self.api, name, &[]).slowly(pause);
        self.fake.aside(ASKS_NAME, answer);
    }

    /// Frames until something is so.
    fn until(&mut self, what: &str, is: impl Fn(&Rig) -> bool) {
        let start = Instant::now();
        while !is(self) {
            self.frame_with(Vec::new());
            assert!(start.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// What the open chat is called.
    fn title(&self) -> &str {
        self.app.ai.chat.as_ref().map_or("", |c| &c.head.title)
    }

    /// What the chats are called that are kept, the last one first.
    fn titles(&self) -> Vec<String> {
        store::chats(&self.app.settings.ai.folder()).into_iter().map(|head| head.title).collect()
    }

    /// The texts of the messages the model was sent last, in the form of either API.
    fn sent(&self) -> String {
        self.fake.asked().last().expect("a request").body["messages"].to_string()
    }
}

fn near(v: &Value, want: f64) {
    let is = v.as_f64().unwrap_or_else(|| panic!("{v} is no number"));
    assert!((is - want).abs() <= 1e-6 * want.abs().max(1.0), "{is} is not {want}");
}

#[test]
fn a_question_is_answered_with_what_the_tools_found() {
    for api in Api::ALL {
        let mut rig = Rig::new("question", api);
        let file = rig.open("rpc3/int16_sine_ramp.rsp");
        let key = SeriesKey { file, series: SeriesId(0) };
        let id = format!("{file}:0");
        rig.model(&[
            (
                "I look.",
                &[("find_series", json!({"query": ""})), ("statistics", json!({"series": [id]}))],
            ),
            ("The **largest** is 1.", &[]),
        ]);
        rig.say("Where is it largest?");
        let kinds: Vec<&str> = rig
            .entries()
            .iter()
            .map(|e| match e {
                Entry::User { .. } => "user",
                Entry::Said(_) => "said",
                Entry::Did(_) => "did",
                Entry::Thought(_) => "thought",
                Entry::Note(_) => "note",
            })
            .collect();
        assert_eq!(kinds, ["user", "said", "did", "did", "said"]);
        let did = rig.did();
        assert!(did.iter().all(|(_, stage, _)| *stage == Stage::Done), "{did:?}");
        let found: Value = serde_json::from_str(did[0].2).unwrap();
        assert_eq!(found["found"], json!(rig.app.dataset(file).unwrap().series.len()));
        let figures: Value = serde_json::from_str(did[1].2).unwrap();
        let handle = rig.app.handle_of(file).unwrap();
        let values = handle.series(key.series).unwrap().to_f64().unwrap();
        near(&figures[0]["max"], values.iter().copied().fold(f64::MIN, f64::max));

        // The model was told what is open, and got both answers in the one request after it.
        let asked = rig.fake.asked();
        assert_eq!(asked.len(), 2);
        let first = asked[0].body["messages"].to_string();
        assert!(first.contains("<viewer>") && first.contains("int16_sine_ramp"), "{first}");
        let second = asked[1].body["messages"].to_string();
        assert!(second.contains("\\\"max\\\"") && second.contains("\\\"found\\\""), "{second}");
        // What a chat begins with stays as it is.
        for part in ["system", "tools"] {
            assert_eq!(asked[0].body[part], asked[1].body[part]);
        }
        let head = &rig.app.ai.chat.as_ref().unwrap().head;
        assert_eq!(head.title, "Where is it largest?");
        assert!(rig.app.ai.last.over < 0.5, "{} over the edge", rig.app.ai.last.over);

        // Nothing changed since: it is not told again.
        rig.model(&[("Yes.", &[])]);
        rig.say("Sure?");
        assert_eq!(rig.sent().matches("<viewer>\\n").count(), 1);
    }
}

#[test]
fn the_server_is_asked_for_the_first_time() {
    let mut rig = Rig::unconnected("setup", Api::OpenAi);
    let setup = rig.app.ai.last.setup.clone().expect("the form");
    assert_eq!((setup.apis.len(), setup.keeps.len()), (2, 3));
    assert!(rig.app.ai.last.input.is_none(), "nothing can be said to nobody");
    // A server that wants another key.
    rig.fake.models(Answer::error(401, "wrong key"));
    let address = rig.fake.connection(rig.api).address;
    let draft = rig.app.ai.setup.as_mut().unwrap();
    draft.name = " Mine ".into();
    draft.api = Api::OpenAi;
    draft.address = address.clone();
    draft.key = "secret".into();
    draft.keep = multi_viewer::ai::setup::Keep::Settings;
    rig.click(setup.connect.unwrap().center());
    let state = rig.app.ai.setup.as_ref().unwrap().state.clone();
    let multi_viewer::ai::setup::State::Failed(why) = state else { panic!("{state:?}") };
    assert!(why.contains("wrong key"), "{why}");
    assert_eq!(rig.app.settings.ai.server, None, "nothing is kept that does not work");

    let models = json!({"data": [{"id": "small"}, {"id": "large"}]});
    rig.fake.models(Answer::whole(200, &models));
    let connect = rig.app.ai.last.setup.as_ref().unwrap().connect.unwrap();
    rig.click(connect.center());
    let server = Server {
        name: "Mine".into(),
        api: Api::OpenAi,
        address,
        key: Key::Settings("secret".into()),
    };
    assert_eq!(rig.app.settings.ai.server, Some(server));
    assert_eq!(rig.app.ai.link, Link::Ready);
    assert!(rig.app.ai.setup.is_none() && rig.app.ai.last.input.is_some());
    // Which one is meant nobody can know.
    assert_eq!(rig.app.ai.model(&rig.app.settings.ai), None);
    rig.act(Act::Pick("large".into()));
    rig.model(&[("Hello.", &[])]);
    rig.say("Hello");
    assert_eq!(rig.fake.asked()[0].body["model"], "large");

    // To change it, the form has what is set, but never shows the key.
    rig.click(rig.app.ai.last.settings.unwrap().center());
    let draft = rig.app.ai.setup.clone().unwrap();
    assert!(draft.key.is_empty() && draft.address.starts_with("http://127.0.0.1"));
    let (same, new) = draft.server(rig.app.settings.ai.server.as_ref()).unwrap();
    assert_eq!((Some(same), new), (rig.app.settings.ai.server.clone(), None));
    // Another name for it, and nobody is asked for that: neither the server nor the chat is another.
    assert_eq!(draft.name, "Mine");
    rig.app.ai.setup.as_mut().unwrap().name = "Yours".into();
    rig.settle();
    let asked = rig.fake.asked().len();
    rig.click(rig.app.ai.last.setup.as_ref().unwrap().connect.unwrap().center());
    let server = rig.app.settings.ai.server.clone().unwrap();
    assert_eq!((server.name.as_str(), server.called()), ("Yours", "Yours".to_owned()));
    assert_eq!((&rig.app.ai.link, rig.fake.asked().len()), (&Link::Ready, asked));
    assert!(rig.app.ai.setup.is_none() && rig.app.ai.chat.is_some());
    assert_eq!(rig.app.settings.ai.model, "large");
    // Without one it is called after where it is.
    let mut named = rig.app.settings.clone();
    named.ai.server.as_mut().unwrap().name.clear();
    rig.app.set_settings(named);
    assert_eq!(rig.app.ai.link, Link::Ready);
    assert_eq!(rig.app.settings.ai.server.as_ref().unwrap().called(), "this computer");
    rig.act(Act::Setup(true));
    rig.act(Act::Disconnect);
    assert_eq!(rig.app.settings.ai.server, None);
    assert!(rig.app.ai.last.setup.is_some());
}

#[test]
fn a_server_without_a_list_of_its_models_is_told_which_one() {
    let mut rig = Rig::unconnected("no list", Api::OpenAi);
    rig.fake.models(Answer::error(404, "not found"));
    let address = rig.fake.connection(rig.api).address;
    let draft = rig.app.ai.setup.as_mut().unwrap();
    draft.address = address;
    rig.act(Act::Try);
    assert!(rig.app.ai.setup.as_ref().unwrap().no_list);
    rig.app.ai.setup.as_mut().unwrap().model = "mine".into();
    rig.act(Act::Try);
    assert_eq!((&rig.app.ai.link, rig.app.settings.ai.model.as_str()), (&Link::Ready, "mine"));
    assert_eq!(rig.app.settings.ai.server.as_ref().unwrap().key, Key::None);
    rig.model(&[("Hello.", &[])]);
    rig.say("Hello");
    assert_eq!(rig.fake.asked()[0].body["model"], "mine");
}

#[test]
fn what_is_written_is_sent_with_enter() {
    let mut rig = Rig::new("typed", Api::Anthropic);
    let input = rig.app.ai.last.input.unwrap();
    rig.click(input.center());
    rig.frame_with(vec![Event::Text("One".into())]);
    let enter = |modifiers| Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    rig.frame_with(vec![enter(Modifiers::SHIFT)]);
    rig.frame_with(vec![Event::Text("two".into())]);
    assert_eq!(rig.app.ai.input, "One\ntwo");
    rig.model(&[("Three.", &[])]);
    rig.frame_with(vec![enter(Modifiers::NONE)]);
    rig.settle();
    assert_eq!(rig.app.ai.input, "");
    assert_eq!(rig.entries()[0], Entry::User { text: "One\ntwo".into(), about: vec![] });
    assert_eq!(rig.entries()[1], Entry::Said("Three.".into()));
    // Nothing is sent where nothing is written.
    rig.frame_with(vec![enter(Modifiers::NONE)]);
    rig.settle();
    assert_eq!(rig.entries().len(), 2);
}

#[test]
fn values_are_told_with_the_place_they_were_at() {
    let mut rig = Rig::new("places", Api::OpenAi);
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let id = format!("{file}:{}", speed.series.0);
    let got = rig.call("statistics", json!({"series": [id]})).unwrap();
    assert!(got[0].get("max_at_place").is_none(), "nobody said where it was: {got}");
    let why = rig.call("values_at", json!({"series": [id], "distances": [100]})).unwrap_err();
    assert!(why.contains("Nobody said where"), "{why}");

    let time = rig.app.info(speed).unwrap().time_base;
    let unit = |s: &tsmodel::SeriesInfo| s.unit.clone();
    let channels = guess(rig.app.dataset(file).unwrap(), time, Kind::LatLon, unit);
    rig.app.act(Action::SetPosition(file, time, channels, true));
    rig.settle();
    let got = rig.call("statistics", json!({"series": [id]})).unwrap();
    let place = &got[0]["max_at_place"];
    let far = place["metres_from_start"].as_f64().unwrap_or_else(|| panic!("{got}"));
    // What was there is what was at that time.
    let there = rig.call("values_at", json!({"series": [id], "distances": [far]})).unwrap();
    near(&there["at"][0]["place"]["metres_from_start"], far);
    let at = got[0]["max_at"].as_f64().unwrap();
    let then = rig.call("values_at", json!({"series": [id], "times": [at]})).unwrap();
    near(&then["at"][0][&id], got[0]["max"].as_f64().unwrap());
    assert_eq!(&then["at"][0]["place"], place);

    let said = rig.call("describe", json!({"id": id})).unwrap();
    assert!(said["position"].is_string(), "{said}");
}

#[test]
fn what_goes_wrong_is_told_to_the_model() {
    let mut rig = Rig::new("wrong", Api::Anthropic);
    let file = rig.open("rpc3/int16_sine_ramp.rsp");
    for (tool, input, says) in [
        ("no_such_tool", json!({}), "There is no tool no_such_tool"),
        ("statistics", json!({}), "The input needs \"series\""),
        ("statistics", json!({"series": ["99:1"]}), "99:1"),
        ("describe", json!({"id": "1", "deep": true}), "There is no \"deep\""),
        ("read_script", json!({"script": "highlights/none"}), "There is no script"),
        ("read_knowledge", json!({"file": "../../settings"}), "is not the name of a file"),
    ] {
        let why = rig.call(tool, input).unwrap_err();
        assert!(why.contains(says), "{tool}: {why}");
        assert!(rig.sent().contains("Done.") || !rig.entries().is_empty());
    }
    // A name does as well as an id, and a text as well as a number.
    let name = rig.app.dataset(file).unwrap().series[0].name.clone();
    let got = rig.call("samples", json!({"series": name, "points": "5"})).unwrap();
    assert!(got["rows"].as_array().is_some_and(|rows| (1..=6).contains(&rows.len())), "{got}");
}

#[test]
fn the_user_switches_tools_off() {
    let mut rig = Rig::new("rules", Api::OpenAi);
    let folder = rig.app.settings.ai.folder();
    store::prepare(&folder).unwrap();
    let rules = |text: &str| std::fs::write(folder.join("tools.json"), text).unwrap();
    rules("{\"samples\": \"off\", \"get_state\": \"ask\"}");
    rig.model(&[("", &[("get_state", json!({}))]), ("Fine.", &[])]);
    rig.say("What is open?");
    let tools = rig.fake.asked()[0].body["tools"].to_string();
    assert!(!tools.contains("\"samples\"") && tools.contains("\"get_state\""));
    // That one asks, though looking never does.
    assert_eq!(rig.did().last().unwrap().1, Stage::Asks);
    assert_eq!(rig.app.ai.at_work(), Some(true));
    let allow = rig.app.ai.last.allow.expect("a button to allow it");
    rig.click(allow.center());
    assert_eq!(rig.did().last().unwrap().1, Stage::Done);
    assert_eq!(rig.entries().last(), Some(&Entry::Said("Fine.".into())));

    // And what is not allowed is said to the model, with what the user wrote.
    rig.model(&[("", &[("get_state", json!({}))]), ("Sorry.", &[])]);
    rig.say("Again");
    rig.say("Not now");
    assert_eq!(rig.did().last().unwrap().1, Stage::Denied);
    assert!(rig.sent().contains("did not allow this, and says: Not now"));

    // A mistake in the file is said before anything begins.
    rules("{\"samples\": \"never\"}");
    rig.act(Act::New);
    rig.say("Hello");
    let Some(Entry::Note(note)) = rig.entries().last() else { panic!("{:?}", rig.entries()) };
    assert!(note.error && note.text.contains("\"samples\" has to be"), "{}", note.text);
}

#[test]
fn a_chat_is_kept_and_goes_on_later() {
    for api in Api::ALL {
        let mut rig = Rig::new("kept", api);
        rig.model(&[("I look.", &[("get_state", json!({}))]), ("Nothing is open.", &[])]);
        rig.say("What is open?");
        let before = rig.entries().to_vec();
        rig.fake.asked();
        rig.act(Act::New);
        assert!(rig.app.ai.chat.is_none());
        rig.act(Act::List(true));
        let listed = rig.app.ai.chats.clone().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title, "What is open?");
        let (id, row, _) = rig.app.ai.last.listed[0].clone();
        rig.click(row.left_center() + Vec2::new(40.0, 0.0));
        assert_eq!(rig.entries(), before);
        // The model goes on with all that was said.
        rig.model(&[("Still nothing.", &[])]);
        rig.say("And now?");
        let sent = rig.sent();
        assert!(sent.contains("Nothing is open.") && sent.contains("And now?"), "{sent}");
        assert_eq!(rig.app.ai.chats, None);

        // Deleting one asks first, and it does not come back.
        rig.act(Act::List(true));
        let trash = rig.app.ai.last.listed[0].2;
        rig.click(trash.center());
        assert_eq!(store::chats(&rig.app.settings.ai.folder()).len(), 1);
        let delete = rig.app.ai.last.listed[0].2;
        assert_ne!(delete, trash);
        rig.click(delete.center());
        assert!(store::chats(&rig.app.settings.ai.folder()).is_empty(), "{id}");
        assert!(rig.app.ai.chat.is_none());
    }
}

#[test]
fn a_chat_is_called_what_the_model_finds_for_it() {
    for api in Api::ALL {
        let mut rig = Rig::new("named", api);
        let file = rig.open("rpc3/int16_sine_ramp.rsp");
        rig.names("\"Where the ramp is largest.\"", Duration::ZERO);
        rig.model(&[("I look.", &[("get_state", json!({}))]), ("At its **end**.", &[])]);
        rig.app.act(Action::AskAi(vec![MadeOf::Series(SeriesKey { file, series: SeriesId(0) })]));
        rig.settle();
        rig.say("Where is this largest?");
        assert_eq!(rig.title(), "Where the ramp is largest");
        assert_eq!(rig.titles(), ["Where the ramp is largest"]);
        assert_eq!(rig.entries().len(), 4, "{:?}", rig.entries());

        // It is asked for once the answer is there. That goes on from what was sent before, and what
        // is said next goes on from it: a server that remembers only the last request it had would
        // read all of the chat again otherwise.
        let messages = |body: &Value| body["messages"].as_array().unwrap().clone();
        let mut named = rig.fake.asked_aside();
        assert_eq!(named.len(), 1);
        let mut named = named.remove(0).body;
        let asks = messages(&named).pop().unwrap().to_string();
        assert!(asks.contains(ASKS_NAME), "{asks}");
        let asked = rig.fake.asked();
        assert_eq!(asked.len(), 2);
        // Once is enough.
        rig.names("Something else", Duration::ZERO);
        rig.model(&[("Yes.", &[])]);
        rig.say("Sure?");
        assert!(rig.fake.asked_aside().is_empty());
        assert_eq!((rig.title(), rig.titles().len()), ("Where the ramp is largest", 1));
        let mut chat = rig.fake.asked().remove(0).body;
        assert!(messages(&named).starts_with(&messages(&asked[1].body)));
        assert!(messages(&chat).starts_with(&messages(&named)));
        assert_eq!(messages(&chat).len(), messages(&named).len() + 2);
        for body in [&mut named, &mut chat] {
            body.as_object_mut().unwrap().remove("messages");
        }
        assert_eq!(named, chat, "all else is the same, too");
    }
}

#[test]
fn a_chat_without_a_name_is_called_by_how_it_begins() {
    let mut rig = Rig::new("unnamed", Api::OpenAi);
    rig.model(&[("Hello.", &[])]);
    rig.say("\n Good morning \nHow are you?");
    assert_eq!((rig.title(), rig.titles()), ("Good morning", vec!["Good morning".to_owned()]));
    assert_eq!(rig.entries().len(), 2, "nobody is told of it: {:?}", rig.entries());
    // An answer is no name.
    rig.names(&"I am fine, and what can I do for you? ".repeat(5), Duration::ZERO);
    rig.model(&[("Fine.", &[])]);
    rig.say("How are you?");
    assert_eq!(rig.title(), "Good morning");
    // It is not asked for ever, and the chat knows nothing of it.
    assert_eq!(rig.fake.asked_aside().len(), 2);
    rig.model(&[("Fine, still.", &[])]);
    rig.say("And now?");
    assert!(!rig.sent().contains(ASKS_NAME) && rig.fake.asked_aside().is_empty());
    // One that is opened later may still get one, and is asked for no name before it has an answer.
    let id = rig.app.ai.chat.as_ref().unwrap().head.id.clone();
    rig.act(Act::New);
    rig.act(Act::Open(id));
    rig.names("Greeting", Duration::ZERO);
    rig.fake.answers([Answer::error(400, "too odd")]);
    rig.say("What is open?");
    assert!(rig.fake.asked_aside().is_empty() && rig.title() == "Good morning");
    rig.model(&[("Nothing.", &[])]);
    rig.say("What is open?");
    assert_eq!((rig.title(), rig.titles()), ("Greeting", vec!["Greeting".to_owned()]));
}

#[test]
fn a_chat_that_is_deleted_in_the_midst_of_an_answer_stays_deleted() {
    let mut rig = Rig::new("deleted at work", Api::OpenAi);
    for _ in 0..20 {
        rig.fake.answers([Answer::reply(rig.api, "Long", &[]).slowly(Duration::from_millis(50))]);
        rig.app.ai.input = "Go".into();
        rig.app.ai.act(Act::Say);
        rig.until("it is at work", |rig| rig.app.ai.at_work().is_some());
        let id = rig.app.ai.chat.as_ref().unwrap().head.id.clone();
        rig.act(Act::Delete(id));
        assert!(rig.titles().is_empty());
    }
}

#[test]
fn a_name_may_come_when_the_chat_is_somewhere_else() {
    let mut rig = Rig::new("late name", Api::Anthropic);
    let pause = Duration::from_millis(60);
    let ask = |rig: &mut Rig, answer: &str| {
        rig.model(&[(answer, &[])]);
        rig.app.ai.input = "What is open?".into();
        rig.app.ai.act(Act::Say);
        rig.until("it is asked for a name", |rig| {
            let said = matches!(rig.entries().last(), Some(Entry::Said(said)) if said == answer);
            said && rig.app.ai.at_work().is_none()
        });
    };
    // The chat is closed before its name is there.
    rig.names("Files that are open", pause);
    ask(&mut rig, "Nothing.");
    assert_eq!(rig.title(), "What is open?");
    rig.act(Act::New);
    assert_eq!(rig.titles(), ["Files that are open"]);

    // It is deleted.
    rig.act(Act::List(true));
    let id = rig.app.ai.last.listed[0].0.clone();
    rig.act(Act::Open(id));
    rig.act(Act::New);
    ask(&mut rig, "Still nothing.");
    let id = rig.app.ai.chat.as_ref().unwrap().head.id.clone();
    rig.until("it is kept", |rig| rig.titles().len() == 2);
    rig.act(Act::Delete(id));
    assert_eq!(rig.titles(), ["Files that are open"], "it does not come back");

    // The user goes on at once: what they say is there, and is answered after the name has come.
    rig.act(Act::New);
    ask(&mut rig, "Nothing yet.");
    rig.model(&[("Nothing now.", &[])]);
    rig.app.ai.input = "And now?".into();
    rig.app.ai.act(Act::Say);
    rig.frame_with(Vec::new());
    assert!(matches!(rig.entries().last(), Some(Entry::User { text, .. }) if text == "And now?"));
    assert_eq!((rig.app.ai.at_work(), rig.title()), (Some(false), "What is open?"));
    rig.settle();
    assert_eq!(rig.title(), "Files that are open");
    assert_eq!(rig.entries().last(), Some(&Entry::Said("Nothing now.".into())));
    assert_eq!(rig.entries().len(), 4, "{:?}", rig.entries());
}

#[test]
fn the_user_calls_a_chat_what_they_like() {
    let mut rig = Rig::new("renamed", Api::OpenAi);
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    for text in ["First", "Second"] {
        rig.act(Act::New);
        rig.model(&[("Hello.", &[])]);
        rig.say(text);
    }
    rig.act(Act::List(true));
    let row = |rig: &Rig, title: &str| {
        let all = rig.app.ai.chats.as_ref().unwrap();
        all.iter().position(|head| head.title == title).unwrap_or_else(|| panic!("no {title}"))
    };
    // What is written takes the place of what it was called.
    let first = row(&rig, "First");
    rig.click(rig.app.ai.last.rename[first].center());
    assert!(rig.app.ai.last.renaming.is_some() && rig.app.ai.last.rename.len() == 1);
    rig.frame_with(vec![Event::Text("Mine".into())]);
    rig.frame_with(vec![key(egui::Key::Enter)]);
    rig.settle();
    assert!(rig.app.ai.last.renaming.is_none());
    assert_eq!(row(&rig, "Mine"), first, "it stays where it is in the list");
    let mut titles = rig.titles();
    titles.sort();
    assert_eq!(titles, ["Mine", "Second"]);

    // Escape leaves it, and so does an empty one.
    let second = row(&rig, "Second");
    rig.click(rig.app.ai.last.rename[second].center());
    rig.frame_with(vec![Event::Text("Not this".into())]);
    rig.frame_with(vec![key(egui::Key::Escape)]);
    rig.settle();
    assert!(rig.app.ai.last.renaming.is_none() && rig.app.ai.chats.is_some());
    rig.click(rig.app.ai.last.rename[second].center());
    rig.frame_with(vec![key(egui::Key::Backspace)]);
    rig.frame_with(vec![key(egui::Key::Enter)]);
    rig.settle();
    assert_eq!(row(&rig, "Second"), second);

    // A click on a chat beside the field has what is written, too, and opens that chat.
    rig.click(rig.app.ai.last.rename[second].center());
    rig.frame_with(vec![Event::Text("Also mine".into())]);
    rig.click(rig.app.ai.last.renaming.unwrap().center() + Vec2::new(0.0, 48.0));
    rig.settle();
    assert_eq!((rig.app.ai.chats.is_none(), rig.title()), (true, "Mine"));
    assert!(rig.titles().contains(&"Also mine".to_owned()));

    // The model finds no better one, however much is said.
    rig.names("What the model likes", Duration::ZERO);
    rig.fake.asked_aside();
    rig.model(&[("Hello again.", &[])]);
    rig.say("Hello");
    assert!(rig.fake.asked_aside().is_empty());
    assert_eq!(rig.title(), "Mine");
    assert!(rig.titles().contains(&"Mine".to_owned()), "{:?}", rig.titles());
}

#[test]
fn a_chat_is_kept_where_the_viewer_is_closed_in_the_midst_of_it() {
    let mut rig = Rig::new("closed", Api::Anthropic);
    rig.app.settings.ai.ask_ui = true;
    rig.open("geo/decimal_degrees.mf4");
    let tab = json!({"tab": "analysis"});
    rig.model(&[("I look first.", &[("get_state", json!({})), ("show_tab", tab)])]);
    rig.say("Show the analyses");
    assert!(rig.app.ai.chat.as_ref().unwrap().asking().is_some());
    let id = rig.app.ai.chat.as_ref().unwrap().head.id.clone();
    eframe::App::on_exit(&mut rig.app, None);
    // As the next time that it is started.
    rig.app.ai.chat = None;
    rig.app.settings.ai.ask_ui = false;
    rig.act(Act::Open(id));
    let stages: Vec<Stage> = rig.did().iter().map(|did| did.1).collect();
    assert_eq!(stages, [Stage::Done, Stage::Stopped]);
    rig.model(&[("Where were we?", &[])]);
    rig.say("Go on");
    let sent = rig.sent();
    assert!(sent.contains("stopped this before it was done") && sent.contains("Go on"), "{sent}");
}

#[test]
fn chats_are_only_kept_where_the_user_wants_that() {
    let mut rig = Rig::new("not kept", Api::OpenAi);
    rig.app.settings.ai.keep_chats = false;
    rig.model(&[("Hello.", &[])]);
    rig.say("Hello");
    rig.act(Act::New);
    assert!(store::chats(&rig.app.settings.ai.folder()).is_empty());
}

#[test]
fn what_goes_on_can_be_stopped_and_a_failure_tried_again() {
    let mut rig = Rig::new("stop", Api::Anthropic);
    let slow = Answer::reply(rig.api, "A long answer", &[]).slowly(Duration::from_secs(5));
    rig.fake.answers([slow]);
    rig.app.ai.input = "Go".into();
    rig.app.ai.act(Act::Say);
    let start = Instant::now();
    while rig.app.ai.at_work().is_none() || rig.fake.asked().is_empty() {
        rig.frame_with(Vec::new());
        assert!(start.elapsed() < Duration::from_secs(20));
    }
    rig.frame_with(Vec::new());
    rig.click(rig.app.ai.last.send.unwrap().center());
    assert!(start.elapsed() < Duration::from_secs(5), "it does not wait for the server");
    assert_eq!(rig.app.ai.at_work(), None);
    assert!(matches!(rig.entries().last(), Some(Entry::Note(n)) if n.text == "Stopped."));

    rig.fake.answers([Answer::error(400, "too odd")]);
    rig.say("Again");
    let Some(Entry::Note(note)) = rig.entries().last() else { panic!("{:?}", rig.entries()) };
    assert!(note.error && note.text.contains("too odd"), "{}", note.text);
    rig.model(&[("Now it works.", &[])]);
    let again = rig.app.ai.last.goes_on.expect("a button to try again");
    rig.click(again.center());
    assert_eq!(rig.entries().last(), Some(&Entry::Said("Now it works.".into())));
}

// --- the tools that work the viewer ------------------------------------------------------------

/// A Python with numpy, if there is one.
fn python() -> bool {
    let named = std::env::var("MULTI_VIEWER_PYTHON").ok().filter(|p| !p.is_empty());
    let python = named.clone().unwrap_or_else(|| post::default_python().to_owned());
    let numpy = std::process::Command::new(&python).args(["-c", "import numpy"]).output();
    let there = numpy.is_ok_and(|o| o.status.success());
    assert!(there || named.is_none(), "MULTI_VIEWER_PYTHON names {python}, which has no numpy");
    if !there {
        eprintln!("skipped: {python} is not there or has no numpy");
    }
    there
}

/// With the scripts that come with the viewer.
fn with_examples(name: &str, api: Api) -> Option<Rig> {
    python().then(|| {
        let mut rig = Rig::new(name, api);
        post::add_standard(&rig.app.settings.post.folder()).unwrap();
        rig.app.act(Action::ReloadScripts);
        rig.settle();
        rig
    })
}

fn id(key: SeriesKey) -> String {
    format!("{}:{}", key.file, key.series.0)
}

fn result_key(v: &Value) -> SeriesKey {
    let (file, series) = v.as_str().and_then(|id| id.split_once(':')).expect("an id");
    SeriesKey { file: file.parse().unwrap(), series: SeriesId(series.parse().unwrap()) }
}

impl Rig {
    fn plots(&self) -> Vec<Vec<SeriesKey>> {
        self.app.pane.model.items.iter().map(|item| item.members.clone()).collect()
    }
}

#[test]
fn where_values_are_large_is_marked_and_shown_on_the_map() {
    let Some(mut rig) = with_examples("large", Api::Anthropic) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let most = rig.call("statistics", json!({"series": [id(speed)]})).unwrap()[0].clone();
    let limit = most["max"].as_f64().unwrap() * 0.9;
    let run = json!({"script": "highlights/Standard Tools/beyond_limit", "on": id(speed),
        "settings": {"limit": limit}});
    let scripts = rig.call("list_scripts", json!({"kind": "highlights"})).unwrap();
    assert!(scripts.to_string().contains("highlights/Standard Tools/beyond_limit"), "{scripts}");
    let found = rig.call("run_script", run.clone()).unwrap();
    assert_eq!(found["kind"], "highlights");
    // The first is the limit, which is at no time.
    let (line, marks) = found["found"].as_array().unwrap().split_first().unwrap();
    assert!(line.get("at").is_none() && !marks.is_empty(), "{found}");
    // It is seen: the series is plotted, though nobody asked for that.
    assert_eq!((rig.app.tab, rig.plots()), (Tab::TimeSeries, vec![vec![speed]]));
    let made = result_key(&found["id"]);
    assert_eq!(rig.app.result(made.file).unwrap().highlights().len(), marks.len() + 1);
    // The largest is within one of them.
    let at = most["max_at"].as_f64().unwrap();
    let within = |mark: &Value| match &mark["at"] {
        Value::Array(span) => (span[0].as_f64().unwrap()..=span[1].as_f64().unwrap()).contains(&at),
        v => v.as_f64() == Some(at),
    };
    assert!(marks.iter().any(within), "{at}: {found}");

    // Nobody said where it was: it is found out, and said.
    let map = rig.call("show_on_map", json!({"series": [id(speed)]})).unwrap();
    assert!(map["note"].as_str().is_some_and(|note| note.contains("Tell the user")), "{map}");
    assert!(map["position"][0]["length"].is_string(), "{map}");
    assert_eq!((rig.app.tab, rig.app.geo.on_map()), (Tab::Geospatial, &[speed][..]));
    // Then what was found has places, and that is said.
    let next = map["next"].as_str().unwrap();
    assert!(next.contains("read_result") && next.contains(found["id"].as_str().unwrap()), "{map}");
    let again = rig.call("read_result", json!({"result": found["id"]})).unwrap();
    assert!(again["found"][1]["place"]["from"].is_object(), "{again}");
    // So has the largest value of all, which is that of one of them.
    let largest = rig.call("statistics", json!({"series": [id(speed)]})).unwrap()[0].clone();
    let highest = again["found"].as_array().unwrap().iter().map(|mark| &mark["highest"]);
    let highest = highest.clone().find(|h| h["at"] == largest["max_at"]).expect("it is told");
    assert_eq!(highest["value"], largest["max"]);
    assert_eq!(highest["place"], largest["max_at_place"], "{again}");
    assert!(highest["place"]["metres_from_start"].is_number(), "{again}");
    // The same is not made twice.
    let twice = rig.call("run_script", run).unwrap();
    assert_eq!((&twice["id"], rig.app.post.results.len()), (&found["id"], 1));
    assert_eq!(rig.app.tab, Tab::Geospatial, "the plots are there as well");
}

#[test]
fn what_is_marked_is_shown_on_the_map_at_once() {
    let Some(mut rig) = with_examples("on-map", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let on_map =
        |script: &str, on: SeriesKey| json!({"script": script, "on": [id(on)], "on_map": true});
    let found =
        rig.call("run_script", on_map("highlights/Standard Tools/extremes", speed)).unwrap();
    assert_eq!((rig.app.tab, rig.app.geo.on_map()), (Tab::Geospatial, &[speed][..]));
    // Which channels were taken is told, and the places with what was found: it takes no more calls.
    assert!(found["map"]["note"].as_str().unwrap().contains("Tell the user"), "{found}");
    assert!(found["found"].to_string().contains("metres_from_start"), "{found}");
    assert!(found.get("next").is_none() && found["map"].get("next").is_none(), "{found}");
    let marks = json!({"series": id(speed), "name": "Here", "on_map": true,
        "marks": [{"at": 12.5, "label": "Here"}]});
    let marked = rig.call("mark", marks).unwrap();
    assert!(marked["found"][0]["place"]["lat"].is_number(), "{marked}");

    let why =
        rig.call("run_script", on_map("analysis/Standard Tools/histogram", speed)).unwrap_err();
    assert!(why.contains("is for highlights"), "{why}");
    // What was nowhere is marked all the same, and why it is on no map is said.
    let path = rig.folder.join("nowhere.csv");
    std::fs::write(&path, "Time,Load\ns,N\n0,1\n1,5\n2,3\n3,4\n").unwrap();
    let file = rig.open(path.to_str().unwrap());
    let load = rig.find(file, "Load");
    let found = rig.call("run_script", on_map("highlights/Standard Tools/extremes", load)).unwrap();
    assert!(!found["found"].as_array().unwrap().is_empty(), "{found}");
    assert!(found["map"].as_str().unwrap().contains("no channels look like a position"));
    assert!(!rig.app.geo.on_map().contains(&load));
}

#[test]
fn what_is_found_in_what_a_script_made_is_told_in_its_unit() {
    let Some(mut rig) = with_examples("of-derived", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = id(rig.find(file, "VehicleSpeed"));
    let run = json!({"script": "timeseries/Standard Tools/derivative", "on": speed});
    let slope = rig.call("run_script", run).unwrap();
    let run = json!({"script": "highlights/Standard Tools/beyond_limit", "on": slope["id"],
        "settings": {"limit": 5}});
    let found = rig.call("run_script", run).unwrap();
    // Not in that of the speed, which it is made from in the end.
    assert_eq!((&found["unit"], &found["of"]), (&json!("km/h/s"), &slope["id"]), "{found}");
    let most = slope["figures"]["max"].as_f64().unwrap();
    for mark in &found["found"].as_array().unwrap()[1..] {
        let highest = mark["highest"]["value"].as_f64().unwrap();
        assert!((5.0..=most).contains(&highest), "{mark}");
        let lowest = mark["lowest"]["value"].as_f64();
        assert!(lowest.is_none_or(|lowest| (5.0..=highest).contains(&lowest)), "{mark}");
    }
}

#[test]
fn an_analysis_is_told_over_what_it_is() {
    let Some(mut rig) = with_examples("over", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let run = |script: &str, settings: Value| json!({"script": script, "on": [id(speed)], "settings": settings});
    // Counts are not taken for speeds, nor speeds for times.
    let bins = rig
        .call("run_script", run("analysis/Standard Tools/histogram", json!({"bins": 10})))
        .unwrap();
    assert_eq!(bins["columns"], json!(["VehicleSpeed [km/h]", "Samples"]), "{bins}");
    let (figures, len) = (&bins["figures"], rig.app.info(speed).unwrap().len);
    assert_eq!((&figures["bins"], &figures["all_of_them"]), (&json!(10), &json!(len)), "{bins}");
    let (from, to) = (figures["from"].as_f64().unwrap(), figures["to"].as_f64().unwrap());
    let fullest = &figures["fullest_bin"];
    assert!(from <= fullest["from"].as_f64().unwrap() && fullest["to"].as_f64().unwrap() <= to);
    let counts = bins["rows"].as_array().unwrap().iter().map(|row| row[1].as_f64().unwrap());
    assert_eq!(fullest["has"].as_f64(), counts.reduce(f64::max), "{bins}");

    let line = rig.call("run_script", run("analysis/Standard Tools/spectrum", json!({}))).unwrap();
    assert!(line["over"].as_str().unwrap().ends_with("[Hz]"), "{line}");
    assert!(line["figures"]["max_at_x"].is_number() && line["figures"]["max_at"].is_null());
    assert!(line["columns"][0].as_str().unwrap().contains("[Hz] from"), "{line}");

    // Where nothing is found, it is said how to go on, and what a setting means can be read.
    let none = run("highlights/Standard Tools/peaks", json!({"least_height": 3000}));
    let none = rig.call("run_script", none).unwrap();
    assert_eq!(none["found"], json!([]));
    assert!(none["next"].as_str().unwrap().contains("change_result"), "{none}");
    let all = rig.call("list_scripts", json!({"kind": "highlights"})).unwrap();
    let mut all = all["scripts"].as_array().unwrap().iter();
    let peaks = all.find(|s| s["script"] == "highlights/Standard Tools/peaks").unwrap();
    assert!(peaks["about"].as_str().unwrap().contains("in % from"), "{peaks}");
    // What a setting does is told with a kind, and of all of them it is too much.
    let label = |told: &Value| {
        let mut settings = told["settings"].as_array().unwrap().iter();
        settings.find(|s| s["name"] == "label").unwrap()["does"].clone()
    };
    assert!(label(peaks).as_str().is_some_and(|does| does.contains("{value}")), "{peaks}");
    let all = rig.call("list_scripts", json!({})).unwrap();
    let mut all = all["scripts"].as_array().unwrap().iter();
    let peaks = all.find(|s| s["script"] == "highlights/Standard Tools/peaks").unwrap();
    assert_eq!(label(peaks), Value::Null);

    // A line is marked as a series is.
    let mark = json!({"series": line["id"], "name": "Known", "marks": [{"at": 2, "value": 1, "label": "2 Hz"}]});
    let marked = rig.call("mark", mark).unwrap();
    assert_eq!((&marked["found"][0]["at"], &marked["found"][0]["value"]), (&json!(2), &json!(1)));
}

/// It knows the scripts from the first message on, and can call them by less than their keys.
#[test]
fn the_scripts_there_are_are_told_at_the_beginning() {
    let Some(mut rig) = with_examples("told", Api::OpenAi) else { return };
    let own = "\"\"\"Mine.\"\"\"\nNAME = \"Own\"\ndef process(series):\n    return []\n";
    for name in ["own", "extremes"] {
        std::fs::write(rig.folder.join(format!("scripts/highlights/{name}.py")), own).unwrap();
    }
    rig.app.act(Action::ReloadScripts);
    rig.settle();
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = id(rig.find(file, "VehicleSpeed"));
    let run = |script: &str| json!({"script": script, "on": [speed]});
    rig.call("get_state", json!({})).unwrap();
    let asked = rig.fake.asked().last().expect("a request").body["messages"][0].clone();
    let told = asked["content"].as_str().expect("what it is told").to_owned();
    for (name, _) in post::STANDARD {
        let key = name.trim_end_matches(".py");
        let listed = told.contains(&format!("- {key}: "));
        assert_eq!(listed, name.ends_with(".py") && !name.contains("/_"), "{name}");
    }
    let (standard, own) = told.split_once("the user's own").expect("two lists");
    assert!(own.contains("- highlights/own: Mine.") && !standard.contains("highlights/own"));
    assert!(standard.contains("look (above | below | outside the band | inside the band)"));
    // With all of its tools and what it is told, that is not too much for a small model.
    assert!(told.len() < 24_000, "{}", told.len());

    let ran = |rig: &mut Rig, script: &str| {
        rig.call("run_script", run(script))?;
        Ok::<_, String>(rig.app.post.results.last().unwrap().script.clone())
    };
    assert_eq!(ran(&mut rig, "highlights/peaks").unwrap(), "highlights/Standard Tools/peaks");
    assert_eq!(ran(&mut rig, "kpi/beyond_limit").unwrap(), "kpi/Standard Tools/beyond_limit");
    assert_eq!(ran(&mut rig, "Moving window").unwrap(), "timeseries/Standard Tools/moving_window");
    assert_eq!(ran(&mut rig, "highlights/extremes").unwrap(), "highlights/extremes");
    assert_eq!(ran(&mut rig, "extremes").unwrap(), "highlights/Standard Tools/extremes");
    let why = ran(&mut rig, "Beyond limit").unwrap_err();
    assert!(
        why.contains("highlights/") && why.contains("kpi/") && why.contains("say which"),
        "{why}"
    );
}

#[test]
fn a_script_is_told_apart_from_what_it_cannot_do() {
    let Some(mut rig) = with_examples("cannot", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = id(rig.find(file, "VehicleSpeed"));
    let run = |script: &str, on: &str, settings: Value| json!({"script": script, "on": [on], "settings": settings});
    let whole = file.to_string();
    for (input, says) in [
        (run("highlights/none", &speed, json!({})), "There is no script"),
        (run("highlights/Standard Tools/beyond_limit", &whole, json!({})), "runs on a series"),
        (
            run("highlights/Standard Tools/beyond_limit", &speed, json!({"over": 3})),
            "has no over: it has",
        ),
        (
            run("highlights/Standard Tools/beyond_limit", &speed, json!({"limit": "much"})),
            "has to be a number",
        ),
        (
            run("highlights/Standard Tools/beyond_limit", &speed, json!({"look": "around"})),
            "one of above, below",
        ),
        (
            json!({"script": "timeseries/Standard Tools/clean", "on": [speed], "range": "time_window"}),
            "is always of the whole",
        ),
    ] {
        let why = rig.call("run_script", input).unwrap_err();
        assert!(why.contains(says), "{says}: {why}");
    }
    assert!(rig.app.post.results.is_empty() && rig.plots().is_empty(), "nothing is half done");
}

#[test]
fn several_of_something_are_a_list_or_a_text() {
    let Some(mut rig) = with_examples("several", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = id(rig.find(file, "VehicleSpeed"));
    let mut run = |figures: Value| {
        rig.call(
            "run_script",
            json!({"script": "kpi/Standard Tools/statistics", "on": [speed], "settings": {"figures": figures}}),
        )
    };
    // The script wants a text with commas in it, and a model may write a list.
    let kpis = run(json!(["max", "max_at"])).unwrap();
    assert_eq!(kpis["of_name"], "VehicleSpeed", "{kpis}");
    assert!(kpis["rows"].to_string().contains("50.4"), "{kpis}");
    let why = run(json!(["max", "nothing"])).unwrap_err();
    assert!(why.contains("nothing is no figure here"), "{why}");
}

#[test]
fn an_expression_is_of_the_series_that_are_listed() {
    let Some(mut rig) = with_examples("expression", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let (speed, whole) = (rig.find(file, "VehicleSpeed"), file.to_string());
    let script = "timeseries/Standard Tools/expression";
    let run = |on: &str, series: Value, expression: &str| json!({"script": script, "on": [on], "settings": {"series": series, "expression": expression}});
    let scripts = rig.call("list_scripts", json!({"kind": "timeseries"})).unwrap().to_string();
    assert!(scripts.contains("a series, a group or a file"), "{scripts}");
    assert!(scripts.contains("a list of ids of series of the same file"), "{scripts}");
    let listed = |rig: &Rig| {
        let d = rig.app.post.results.last().unwrap();
        assert!(d.failure.is_none(), "{:?}", d.failure);
        post::chosen::list_of(&d.settings["series"]).unwrap()
    };
    // By an id, by several, with an alias or without.
    let v = json!([{"id": id(speed), "alias": "v"}]);
    rig.call("run_script", run(&whole, v, "2 * v")).unwrap();
    let all = listed(&rig);
    assert_eq!((all[0].series, all[0].alias.as_str()), (Some(speed.series), "v"));
    rig.call("run_script", run(&whole, json!(id(speed)), "3 * series[0]")).unwrap();
    assert_eq!(listed(&rig)[0].series, Some(speed.series));
    // On a series that itself is the first, unless it is said otherwise.
    rig.call("run_script", json!({"script": script, "on": [id(speed)]})).unwrap();
    assert_eq!(listed(&rig)[0].series, None);
    rig.call("run_script", run(&id(speed), json!([id(speed)]), "t")).unwrap();
    assert_eq!(listed(&rig)[0].series, None);
    let n = rig.app.post.results.len();
    let other = rig.open("hdf5/compounds.h5");
    let foreign = id(rig.find(other, "value"));
    for (series, says) in [(json!([foreign]), "same file"), (json!(["9:9"]), "9:9")] {
        let why = rig.call("run_script", run(&whole, series, "t")).unwrap_err();
        assert!(why.contains(says), "{why}");
    }
    assert_eq!(rig.app.post.results.len(), n);
    let why = rig.call("run_script", run(&whole, json!([id(speed)]), "np.load('x')")).unwrap_err();
    assert!(why.contains("np.load cannot be used in an expression"), "{why}");
}

#[test]
fn results_are_changed_and_removed() {
    let Some(mut rig) = with_examples("results", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let run = |script: &str| json!({"script": script, "on": [id(speed)]});
    // A derived series is plotted below what it is of, and other things in their tabs.
    let smooth = rig.call("run_script", run("timeseries/Standard Tools/moving_window")).unwrap();
    let smooth = result_key(&smooth["id"]);
    assert_eq!((rig.app.tab, rig.plots()), (Tab::TimeSeries, vec![vec![smooth]]));
    let histogram = rig.call("run_script", run("analysis/Standard Tools/histogram")).unwrap();
    assert_eq!(rig.app.tab, Tab::Analysis);
    assert!(histogram["rows"].is_array(), "{histogram}");
    let kpis = rig.call("run_script", run("kpi/Standard Tools/statistics")).unwrap();
    assert_eq!(rig.app.tab, Tab::Kpi);
    assert!(kpis["rows"].as_array().is_some_and(|rows| !rows.is_empty()), "{kpis}");

    let state = rig.call("get_state", json!({})).unwrap();
    let (page, table) =
        (&state["analysis_pages"][0]["plots"][0], &state["kpi_pages"][0]["plots"][0]);
    assert_eq!((&page["plot"], &table["plot"]), (&json!("a1"), &json!("k1")), "{state}");
    let first = kpis["rows"][0][0].as_str().unwrap().to_owned();
    let view = json!({"table": "k1", "shown": "bars", "sort_by": first, "largest_first": true});
    let table = rig.call("table_view", view).unwrap();
    assert_eq!(table["rows"].as_array().unwrap().len(), 1, "{table}");
    rig.call("arrange_plot", json!({"plot": "a1", "log_y": true})).unwrap();
    assert_eq!(rig.app.analysis.pages.active().items()[0].log, [None, Some(true)]);
    // On a page they are counted as it is read, and told in that order.
    let octaves = rig.call("run_script", run("analysis/Standard Tools/spectrum")).unwrap();
    let on_page = |rig: &mut Rig| -> Vec<Value> {
        let state = rig.call("get_state", json!({})).unwrap();
        let plots = state["analysis_pages"][0]["plots"].as_array().unwrap().clone();
        plots.iter().map(|plot| plot["of"][0].clone()).collect()
    };
    assert_eq!(on_page(&mut rig), [histogram["id"].clone(), octaves["id"].clone()]);
    rig.call("arrange_plot", json!({"plot": octaves["id"], "position": 1})).unwrap();
    assert_eq!(on_page(&mut rig), [octaves["id"].clone(), histogram["id"].clone()]);
    rig.call("remove_results", json!({"results": [octaves["id"]]})).unwrap();

    // Changed, it is made again, and seen.
    let settings =
        rig.app.post.script("timeseries/Standard Tools/moving_window").unwrap().settings.clone();
    let set = settings.iter().find(|s| s.default.is_number()).expect("a number to set");
    let twice = json!(set.default.as_f64().unwrap() * 2.0);
    let change =
        json!({"result": id(smooth), "settings": {(set.name.clone()): twice}, "name": "Smooth"});
    let changed = rig.call("change_result", change).unwrap();
    assert_eq!((&changed["id"], &changed["alias"]), (&json!(id(smooth)), &json!("Smooth")));
    assert_eq!(rig.app.result(smooth.file).unwrap().settings[&set.name].as_f64(), twice.as_f64());
    assert_eq!(rig.app.tab, Tab::TimeSeries);
    rig.call("remove_results", json!({"results": [id(smooth), histogram["id"]]})).unwrap();
    assert_eq!(rig.app.post.results.len(), 1);
    assert!(rig.plots().is_empty() && rig.app.analysis.pages.plotted().is_empty());
}

#[test]
fn the_tools_say_the_same_whatever_the_user_reads() {
    let told = |lang: Lang| {
        let mut rig = with_examples(lang.is().code, Api::OpenAi)?;
        let mut settings = rig.app.settings.clone();
        settings.locale.language = Pick::Of(lang);
        settings.locale.decimal = Decimal::ALL[usize::from(lang != Lang::ENGLISH)];
        rig.app.set_settings(settings);
        let file = rig.open("geo/decimal_degrees.mf4");
        let speed = id(rig.find(file, "VehicleSpeed"));
        let run = |script: &str, settings: Value| json!({"script": script, "on": [speed], "settings": settings});
        let mut all = Vec::new();
        for (tool, input) in [
            ("list_scripts", json!({})),
            (
                "run_script",
                run("timeseries/Standard Tools/moving_window", json!({"window": 5, "ends": "cut"})),
            ),
            (
                "run_script",
                run("analysis/Standard Tools/spectrum", json!({"show": "power density"})),
            ),
            ("run_script", run("analysis/Standard Tools/spectrogram", json!({}))),
            ("run_script", run("highlights/Standard Tools/beyond_limit", json!({"limit": 60.5}))),
            (
                "run_script",
                run("highlights/Standard Tools/beyond_limit", json!({"look": "around"})),
            ),
            ("run_script", run("kpi/Standard Tools/time_in_zones", json!({"limits": "10.5, 20"}))),
            ("table_view", json!({"table": "k1", "sort_by": "From 20", "largest_first": true})),
            ("table_view", json!({"table": "k1", "sort_by": "Nothing"})),
            ("show_on_map", json!({"series": [speed]})),
            ("statistics", json!({"series": [speed]})),
            ("get_state", json!({})),
        ] {
            let said = rig.call(tool, input.clone());
            let said = said.map_or_else(|e| e, |v| serde_json::to_string_pretty(&v).unwrap());
            // What the user has it called instead is told besides, and is what is different. So is
            // the name of a page, which is that on its tab.
            let said = said.lines().filter(|l| !l.contains("\"user_sees_name\""));
            let said = said.map(|l| l.trim_end_matches(',').replace("Analyse 1", "Analysis 1"));
            all.push(format!("{tool} {input}\n{}", said.collect::<Vec<_>>().join("\n")));
        }
        let begins = rig.fake.asked().last()?.body["messages"][0].to_string();
        let made: Vec<String> = rig.app.post.results.iter().map(|d| d.label()).collect();
        Some((all, begins, made))
    };
    let Some((english, begins, made)) = told(Lang::ENGLISH) else { return };
    let (german, beginnt, gemacht) = told(Lang::GERMAN).unwrap();
    for (english, german) in english.iter().zip(&german) {
        for (english, german) in english.lines().zip(german.lines()) {
            assert_eq!(english, german);
        }
        assert_eq!(english.lines().count(), german.lines().count(), "{german}");
    }
    // The model knows which language the user has it in; and what was made is in that.
    assert!(!begins.contains("German") && beginnt.contains("The viewer is in German"));
    assert_eq!((made.len(), gemacht.len()), (5, 5));
    let set = gemacht.join("\n");
    assert!(set.contains("Gleitendes Fenster (Ränder = abschneiden; Fenster = 5,0)"), "{set}");
}

#[test]
fn plots_are_put_and_arranged() {
    let mut rig = Rig::new("plots", Api::OpenAi);
    let file = rig.open("geo/decimal_degrees.mf4");
    let keys: Vec<SeriesKey> = rig
        .app
        .dataset(file)
        .unwrap()
        .series
        .iter()
        .filter(|s| !s.is_master && s.dtype.is_plottable())
        .map(|s| SeriesKey { file, series: s.id })
        .take(3)
        .collect();
    let [a, b, c] = keys[..] else { panic!("three series") };
    let ids = json!([id(a), id(b), id(c)]);
    let got = rig.call("plot", json!({"series": ids})).unwrap();
    assert_eq!(got["plotted"].as_array().unwrap().len(), 3);
    assert_eq!(rig.plots(), [vec![a], vec![b], vec![c]]);
    rig.call("plot", json!({"series": [id(a), id(b)], "together": "own_axes"})).unwrap();
    assert_eq!(rig.plots(), [vec![c], vec![a, b]]);
    let group = rig.app.pane.model.items[1].clone();
    assert_eq!(group.mode, GroupMode::Shared);
    // By the id it was told, or by what is in it.
    let state = rig.call("get_state", json!({})).unwrap();
    let plot = state["plots"][1]["plot"].clone();
    assert_eq!(
        (plot.as_str().unwrap()[1..].parse().ok(), &state["plots"][1]["lines"]),
        (Some(group.id), &json!("own_axes"))
    );
    rig.call("arrange_plot", json!({"plot": plot, "lines": "same_axis", "position": 1})).unwrap();
    assert_eq!(rig.plots(), [vec![a, b], vec![c]]);
    assert_eq!(rig.app.pane.model.items[0].mode, GroupMode::Same);
    rig.call("arrange_plot", json!({"plot": id(c), "join": plot})).unwrap();
    assert_eq!(rig.plots(), [vec![a, b, c]]);
    // Two single plots are a group as Plot Settings have it, unless it is said how.
    for (lines, mode) in [(None, GroupMode::Shared), (Some("same_axis"), GroupMode::Same)] {
        rig.call("unplot", json!({"all": true})).unwrap();
        rig.call("plot", json!({"series": ids})).unwrap();
        let mut ask = json!({"plot": id(b), "join": id(a)});
        if let Some(lines) = lines {
            ask["lines"] = json!(lines);
        }
        rig.call("arrange_plot", ask).unwrap();
        assert_eq!(rig.plots(), [vec![a, b], vec![c]]);
        assert_eq!(rig.app.pane.model.items[0].mode, mode);
    }
    let plot = json!(id(a));
    rig.call("arrange_plot", json!({"plot": id(c), "join": plot})).unwrap();
    rig.call("arrange_plot", json!({"plot": plot, "take_out": id(a)})).unwrap();
    assert_eq!(rig.plots(), [vec![b, c], vec![a]]);
    let why = rig.call("arrange_plot", json!({"plot": plot, "lines": "beside"})).unwrap_err();
    assert!(why.contains("there are stacked, same_axis, own_axes"), "{why}");
    let why = rig.call("arrange_plot", json!({"plot": "p99", "minimised": true})).unwrap_err();
    assert!(why.contains("There is no plot p99"), "{why}");

    let [from, to] = rig.app.pane.extent.unwrap();
    let part = [from + (to - from) * 0.25, from + (to - from) * 0.5];
    rig.call("set_time_window", json!({"from": part[0], "to": part[1]})).unwrap();
    assert_eq!(rig.app.pane.window(), Some(part));
    let why = rig.call("set_time_window", json!({"from": to + 10.0, "to": to + 20.0})).unwrap_err();
    assert!(why.contains("Nothing is plotted there"), "{why}");
    rig.call("set_time_window", json!({"all": true})).unwrap();
    assert_eq!((rig.app.pane.window(), rig.app.pane.x_view), (None, Some([from, to])));
    rig.call("pin_cursor", json!({"series": id(a), "time": part[0]})).unwrap();
    assert_eq!(rig.app.pane.pins.len(), 1);
    rig.call("unplot", json!({"all": true})).unwrap();
    assert!(rig.plots().is_empty());
    assert!(rig.call("unplot", json!({"series": [id(a)]})).is_err());
}

#[test]
fn series_are_shown_otherwise() {
    let mut rig = Rig::new("series", Api::Anthropic);
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let set = |more: Value| {
        let mut input = json!({"series": [id(speed)]});
        input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        input
    };
    let unit = rig.app.unit_of(speed).label().to_owned();
    let to = if unit == "km/h" { "m/s" } else { "km/h" };
    let got = rig
        .call(
            "set_series",
            set(json!({"show_in": to, "alias": "v", "scale": 2,
        "colour": "#FF8800", "line": "staircase"})),
        )
        .unwrap();
    let sees = &got["series"][0]["user_sees"];
    assert_eq!((&sees["unit"], &got["series"][0]["unit"]), (&json!(to), &json!(unit)));
    let by = if to == "m/s" { 2.0 / 3.6 } else { 2.0 * 3.6 };
    assert!((sees["value_times"].as_f64().unwrap() / by - 1.0).abs() < 1e-5, "{sees}");
    assert!(got["note"].as_str().unwrap().contains("Convert what you tell"), "{got}");
    // What is worked out says so, too.
    let all = rig.call("statistics", json!({"series": [id(speed)]})).unwrap();
    assert_eq!((&all[0]["user_sees"], &all[0]["unit"]), (sees, &json!(unit)), "{all}");
    let got = rig.call("set_series", set(json!({"offset": 3}))).unwrap();
    let plus = got["series"][0]["user_sees"]["plus"].as_f64().unwrap();
    assert!((plus / (3.0 * by) - 1.0).abs() < 1e-5, "{got}");
    assert_eq!(rig.app.aliases.of(Named::Series(speed)), Some("v"));
    assert_eq!((rig.app.transform(speed).scale, rig.app.transform(speed).offset), (2.0, 3.0));
    assert_eq!(rig.app.colour_of(speed), Some(egui::Color32::from_rgb(0xff, 0x88, 0)));
    let factor = rig.app.conversion(speed).unwrap().factor;
    assert!((factor - if to == "m/s" { 1.0 / 3.6 } else { 3.6 }).abs() < 1e-9, "{factor}");
    for (more, says) in [
        (json!({"show_in": "bar"}), "cannot be converted to bar"),
        (json!({"unit": "bar"}), "as the file says"),
        (json!({"colour": "greenish"}), "There is no colour greenish"),
        // None of it is done where a part of it cannot be.
        (json!({"scale": 5, "show_in": "bar"}), "cannot be converted"),
        (json!({}), "Say what is to change"),
    ] {
        let why = rig.call("set_series", set(more)).unwrap_err();
        assert!(why.contains(says), "{says}: {why}");
    }
    assert_eq!(rig.app.transform(speed).scale, 2.0);
    rig.call("set_series", set(json!({"reset": true, "alias": "", "show_in": "file"}))).unwrap();
    assert!(rig.app.transform(speed).is_identity() && rig.app.conversion(speed).is_none());
    assert_eq!(rig.app.series_name(speed).to_string(), "VehicleSpeed");
}

#[test]
fn highlights_are_given_one_of_their_colours() {
    let Some(mut rig) = with_examples("marked", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = id(rig.find(file, "VehicleSpeed"));
    let run = json!({"script": "highlights/Standard Tools/extremes", "on": [speed]});
    rig.call("run_script", run).unwrap();
    let marks = rig.app.post.results.last().unwrap().key();
    let (name, colour, ink) = rig.app.choices_for(marks)[4].clone();
    assert_ne!(rig.app.colour_of(marks), Some(ink));
    rig.call("set_series", json!({"series": [id(marks)], "colour": name})).unwrap();
    assert_eq!(rig.app.colour_of(marks), Some(ink), "{colour:?}");
    // The two have other colours, and each is told which.
    let both = json!({"series": [speed, id(marks)], "colour": name});
    let why = rig.call("set_series", both).unwrap_err();
    assert!(why.contains(&format!("There is no colour {name}")), "{why}");
}

#[test]
fn a_position_is_said_and_found() {
    let mut rig = Rig::new("position", Api::OpenAi);
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let time = rig.app.info(speed).unwrap().time_base;
    let unit = |s: &tsmodel::SeriesInfo| s.unit.clone();
    // What likely is one is told before anybody said so.
    let state = rig.call("get_state", json!({})).unwrap();
    assert_eq!(state["files"][0]["position_likely"], "GPS_Latitude, GPS_Longitude", "{state}");
    let is = guess(rig.app.dataset(file).unwrap(), time, Kind::LatLon, unit).unwrap();
    let [x, y] = [is.x[0], is.y[0]].map(|series| id(SeriesKey { file, series }));
    let set = json!({"series": id(speed), "x": [x], "y": [y], "kind": "degrees"});
    let got = rig.call("set_position", set).unwrap();
    assert!(got["position"][0]["length"].is_string(), "{got}");
    assert_eq!(**rig.app.position(file, time).unwrap(), is);
    assert_eq!(rig.app.tab, Tab::Geospatial);
    // One that is none is said to be none.
    let set = json!({"series": id(speed), "x": id(speed), "y": id(speed), "kind": "degrees"});
    let why = rig.call("set_position", set).unwrap_err();
    assert!(why.contains("cannot be its position"), "{why}");
    let other = rig.open("geo/no_position.parquet");
    let some = rig.app.dataset(other).unwrap().series.iter().find(|s| !s.is_master).unwrap().id;
    let some = SeriesKey { file: other, series: some };
    let files = rig.call("get_state", json!({})).unwrap()["files"].clone();
    assert_eq!(files[0]["position"], "GPS_Latitude, GPS_Longitude", "{files}");
    assert!(files[1].get("position").is_none() && files[1].get("position_likely").is_none());
    let why = rig.call("show_on_map", json!({"series": [id(some)]})).unwrap_err();
    assert!(why.contains("no channels look like a position"), "{why}");
}

/// What the model wants has to be allowed or not, by its kind and by the two checkboxes.
#[test]
fn the_checkboxes_say_what_has_to_be_allowed() {
    let mut rig = Rig::new("asks", Api::Anthropic);
    let file = rig.open("rpc3/int16_sine_ramp.rsp");
    let key = SeriesKey { file, series: SeriesId(0) };
    let plot = ("plot", json!({"series": [id(key)]}));
    assert!(rig.app.settings.ai.ask_code && !rig.app.settings.ai.ask_ui, "as it is at first");
    rig.call(plot.0, plot.1.clone()).unwrap();
    assert_eq!(rig.plots(), [vec![key]]);
    rig.call("unplot", json!({"all": true})).unwrap();

    // The second of the two is that for the UI.
    assert!(rig.app.ai.last.asks.is_empty(), "they are in a menu");
    rig.click(rig.app.ai.last.approvals.unwrap().center());
    rig.click(rig.app.ai.last.asks[1].center());
    assert!(rig.app.settings.ai.ask_ui && rig.app.settings.ai.ask_code);
    // Both can be set before it closes, which a click beside it does.
    assert_eq!(rig.app.ai.last.asks.len(), 2);
    rig.click(rig.app.ai.last.input.unwrap().left_center() + Vec2::new(4.0, 0.0));
    assert!(rig.app.ai.last.asks.is_empty());
    rig.model(&[("", &[(plot.0, plot.1.clone())]), ("As you like.", &[])]);
    rig.say("Plot it");
    assert_eq!(rig.did().last().unwrap().1, Stage::Asks);
    assert!(rig.plots().is_empty(), "nothing is done before it is allowed");
    // Looking is never asked for, whatever is ticked.
    rig.click(rig.app.ai.last.deny.unwrap().center());
    assert_eq!(rig.did().last().unwrap().1, Stage::Denied);
    assert!(rig.plots().is_empty() && rig.sent().contains("did not allow this"));
    rig.model(&[("", &[("get_state", json!({})), (plot.0, plot.1.clone())]), ("Done.", &[])]);
    rig.say("Plot it now");
    let did: Vec<Stage> = rig.did().iter().rev().take(2).map(|d| d.1).collect();
    assert_eq!(did, [Stage::Asks, Stage::Done]);
    rig.click(rig.app.ai.last.allow.unwrap().center());
    assert_eq!(rig.plots(), [vec![key]]);

    // Closing a file always asks.
    rig.click(rig.app.ai.last.approvals.unwrap().center());
    rig.click(rig.app.ai.last.asks[1].center());
    rig.click(rig.app.ai.last.input.unwrap().left_center() + Vec2::new(4.0, 0.0));
    assert!(!rig.app.settings.ai.ask_ui);
    rig.model(&[("", &[("close_file", json!({"file": file.to_string()}))]), ("Closed.", &[])]);
    rig.say("Close it");
    assert_eq!(rig.did().last().unwrap().1, Stage::Asks);
    assert_eq!(rig.app.files.len(), 1);
    rig.click(rig.app.ai.last.allow.unwrap().center());
    assert!(rig.app.files.is_empty());
}

#[test]
fn the_ai_asks_and_the_user_answers() {
    for api in Api::ALL {
        let mut rig = Rig::new("question", api);
        let ask = |several: bool| json!({"question": "Which one?", "options": ["Front", "Rear"], "several": several});
        rig.model(&[("", &[("ask_user", ask(false))]), ("The rear one.", &[])]);
        rig.say("Plot the speed");
        assert_eq!((rig.app.ai.last.options.len(), rig.app.ai.at_work()), (2, Some(true)));
        rig.click(rig.app.ai.last.options[1].center());
        assert_eq!(rig.returned(), Ok(json!("Rear")));
        assert!(rig.sent().contains("Rear"));
        // Several are picked first; and what is written is an answer as well.
        rig.model(&[("", &[("ask_user", ask(true))]), ("Both.", &[])]);
        rig.say("Again");
        for i in [0, 1] {
            rig.click(rig.app.ai.last.options[i].left_center() + Vec2::new(8.0, 0.0));
        }
        rig.click(rig.app.ai.last.allow.unwrap().center());
        assert_eq!(rig.returned(), Ok(json!("Front, Rear")));
        rig.model(&[("", &[("ask_user", ask(false))]), ("Fine.", &[])]);
        rig.say("Again");
        rig.say("The one in the middle");
        assert_eq!(rig.returned(), Ok(json!("The one in the middle")));
        assert_eq!(rig.entries().last(), Some(&Entry::Said("Fine.".into())));
    }
}

#[test]
fn what_the_ai_changed_is_taken_back() {
    let Some(mut rig) = with_examples("undo", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let (speed, other) = {
        let speed = rig.find(file, "VehicleSpeed");
        let of = |s: &&tsmodel::SeriesInfo| {
            !s.is_master && s.id != speed.series && s.dtype.is_plottable()
        };
        let other = rig.app.dataset(file).unwrap().series.iter().find(of).unwrap().id;
        (speed, SeriesKey { file, series: other })
    };
    // The user has something of their own, among it what a script made.
    rig.app.act(Action::Plot(other));
    rig.app.act(Action::AddResult(other.into(), "timeseries/Standard Tools/moving_window".into()));
    rig.settle();
    let own = rig.app.post.results[0].key();
    let before = rig.plots();
    assert_eq!(before, [vec![other], vec![own]]);
    rig.model(&[
        (
            "",
            &[
                ("set_series", json!({"series": [id(speed)], "alias": "v", "scale": 2})),
                (
                    "run_script",
                    json!({"script": "highlights/Standard Tools/extremes", "on": [id(speed)]}),
                ),
                (
                    "run_script",
                    json!({"script": "kpi/Standard Tools/statistics", "on": [id(speed)]}),
                ),
                ("show_on_map", json!({"series": [id(speed)]})),
                ("remove_results", json!({"results": [id(own)]})),
            ],
        ),
        ("Done.", &[]),
    ]);
    rig.say("Do a lot");
    assert!(rig.did().iter().all(|d| d.1 == Stage::Done), "{:?}", rig.did());
    assert_eq!((rig.app.tab, rig.app.post.results.len()), (Tab::Geospatial, 2));
    assert_eq!(rig.plots(), [vec![other], vec![speed]]);

    let [(at, undo)] = rig.app.ai.last.undo[..] else { panic!("{:?}", rig.app.ai.last.undo) };
    assert_eq!(at, 0);
    rig.click(undo.center());
    assert_eq!((rig.app.tab, rig.plots()), (Tab::TimeSeries, before.clone()));
    assert!(rig.app.transform(speed).is_identity() && rig.app.geo.on_map().is_empty());
    let time = rig.app.info(speed).unwrap().time_base;
    assert_eq!(rig.app.position(file, time), None);
    assert_eq!(rig.app.series_name(speed).to_string(), "VehicleSpeed");
    assert!(rig.app.kpi.pages.plotted().is_empty());
    // What was removed is there again, and has values.
    assert_eq!(rig.app.post.results.len(), 1);
    assert!(matches!(rig.app.data.get(&own), Some(SeriesData::Ready(_))));

    // The model is told, once; and it can be had again.
    rig.model(&[("Very well.", &[])]);
    rig.say("I did not want that");
    let sent = rig.sent();
    assert_eq!(sent.matches("took back what you changed after they said: Do a lot").count(), 1);
    let redo = rig.app.ai.last.undo[0].1;
    rig.click(redo.center());
    assert_eq!((rig.app.post.results.len(), rig.app.geo.on_map()), (2, &[speed][..]));
    assert_eq!(rig.plots(), [vec![other], vec![speed]]);

    // What the user did since is not lost unasked.
    rig.app.act(Action::Unplot(other));
    rig.settle();
    rig.click(rig.app.ai.last.undo[0].1.center());
    assert_eq!(rig.plots(), [vec![speed]], "it asks first");
    let [_, cancel] = rig.app.ai.last.sure.expect("a question");
    rig.click(cancel.center());
    assert_eq!((rig.plots(), rig.app.ai.last.sure), (vec![vec![speed]], None));
    rig.click(rig.app.ai.last.undo[0].1.center());
    let [all, _] = rig.app.ai.last.sure.expect("a question");
    rig.click(all.center());
    assert_eq!(rig.plots(), before);
}

#[test]
fn what_is_only_looked_at_leaves_nothing_to_undo() {
    let mut rig = Rig::new("nothing", Api::OpenAi);
    let file = rig.open("rpc3/int16_sine_ramp.rsp");
    let key = SeriesKey { file, series: SeriesId(0) };
    rig.call("statistics", json!({"series": [id(key)]})).unwrap();
    assert!(rig.app.ai.last.undo.is_empty());
    rig.call("plot", json!({"series": [id(key)]})).unwrap();
    assert_eq!(rig.app.ai.last.undo.len(), 1);
    // After the file is gone, what was plotted of it does not come back.
    rig.call("unplot", json!({"all": true})).unwrap();
    rig.app.act(Action::CloseFile(file));
    rig.settle();
    let at = rig.app.ai.last.undo.last().unwrap().0;
    rig.act(Act::Undo(at, true));
    assert!(rig.app.files.is_empty() && rig.plots().is_empty());
}

#[test]
fn a_file_is_opened_once_that_is_allowed() {
    let mut rig = Rig::new("open", Api::OpenAi);
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated");
    let path = data.join("rpc3/int16_sine_ramp.rsp").display().to_string();
    rig.model(&[("", &[("open_file", json!({"path": path}))]), ("Open.", &[])]);
    rig.say("Open it");
    assert!(rig.app.files.is_empty());
    rig.click(rig.app.ai.last.allow.unwrap().center());
    let got = rig.returned().unwrap();
    assert_eq!((rig.app.files.len(), &got["new"]), (1, &json!(true)), "{got}");
    rig.model(&[("", &[("open_file", json!({"path": "/no/such.mf4"}))]), ("No.", &[])]);
    rig.say("And that");
    rig.click(rig.app.ai.last.allow.unwrap().center());
    assert!(rig.returned().unwrap_err().contains("There is no"));
}

// --- code, drafts, the user's own tools and what is to be remembered -----------------------------

impl Rig {
    /// Have the model call a tool that asks, and allow it.
    fn allowed(&mut self, tool: &str, input: Value) -> Result<Value, String> {
        self.model(&[("", &[(tool, input)]), ("Done.", &[])]);
        self.say("Do it");
        assert_eq!(self.did().last().unwrap().1, Stage::Asks, "{:?}", self.did());
        self.click(self.app.ai.last.allow.unwrap().center());
        self.returned()
    }

    /// What the user reads of the last call.
    fn says(&self) -> &str {
        let says = |e: &'_ Entry| matches!(e, Entry::Did(_));
        match self.entries().iter().rev().find(|e| says(e)) {
            Some(Entry::Did(did)) => &did.says,
            _ => "",
        }
    }

    fn scratch(&self) -> PathBuf {
        let id = &self.app.ai.chat.as_ref().unwrap().head.id;
        self.folder.join("llm/scratch").join(id)
    }
}

const STOPS: &str = "\"\"\"Where the series is slow.\"\"\"\n\nimport numpy as np\n\nNAME = \"Slow\"\n\
                     SETTINGS = {\"below\": 5.0}\n\n\ndef process(series, below):\n    \
                     i = int(np.nanargmin(series.values))\n    \
                     return [{\"x\": series.time[i], \"y\": series.values[i], \"label\": \"Slow\"}]\n";

/// Two stretches side by side: the one stays what it is while the other is looked at.
#[test]
fn a_script_is_run_on_a_stretch_of_time() {
    let Some(mut rig) = with_examples("stretch", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let run = |from: f64, to: f64| json!({"script": "analysis/Standard Tools/histogram", "on": [id(speed)], "from": from, "to": to});
    let early = rig.call("run_script", run(0.0, 8.0)).unwrap();
    assert_eq!(early["range"], json!({"from": 0, "to": 8}), "{early}");
    let late = rig.call("run_script", run(20.0, 30.0)).unwrap();
    assert_ne!(early["id"], late["id"]);
    rig.call("plot", json!({"series": [id(speed)]})).unwrap();
    rig.call("set_time_window", json!({"from": 40, "to": 50})).unwrap();
    let again = rig.call("read_result", json!({"result": early["id"]})).unwrap();
    assert_eq!((&again["rows"], &again["range"]), (&early["rows"], &early["range"]));
    assert_ne!(again["rows"], late["rows"]);
    // Its settings show the times, and the chat says them.
    assert!(rig.app.post.results[0].label().contains("0 s – 8 s"));
    for (input, says) in [
        (json!({"from": 3.0}), "both"),
        (json!({"from": 3.0, "to": 1.0}), "before"),
        (json!({"from": 1, "to": 2, "script": "timeseries/Standard Tools/clean"}), "leave out"),
    ] {
        let mut all = run(0.0, 1.0);
        all.as_object_mut().unwrap().remove("to");
        all.as_object_mut().unwrap().extend(input.as_object().unwrap().clone());
        let why = rig.call("run_script", all).unwrap_err();
        assert!(why.contains(says), "{says}: {why}");
    }
}

#[test]
fn units_are_told_as_the_file_has_them() {
    let mut rig = Rig::new("units", Api::OpenAi);
    let path = rig.folder.join("engine.csv");
    std::fs::write(&path, "Time,Engine,Speed\ns,rpm,km/h\n0,800,0\n1,900,1\n2,950,3\n").unwrap();
    let file = rig.open(path.to_str().unwrap());
    let (engine, speed) = (rig.find(file, "Engine"), rig.find(file, "Speed"));
    let told = rig.call("statistics", json!({"series": [id(engine), id(speed)]})).unwrap();
    assert_eq!((&told[0]["unit"], &told[1]["unit"]), (&json!("rpm"), &json!("km/h")), "{told}");
    // A script has it in another way, which is said only where it is so.
    assert_eq!(told[0]["unit_in_scripts"], json!("{rev}/min"), "{told}");
    assert!(told[1].get("unit_in_scripts").is_none(), "{told}");
}

#[test]
fn a_file_stands_for_the_series_in_it() {
    let mut rig = Rig::new("within", Api::Anthropic);
    let file = rig.open("geo/decimal_degrees.mf4");
    let (speed, whole) = (rig.find(file, "VehicleSpeed"), file.to_string());
    let group = rig.app.info(speed).unwrap().group.unwrap();
    let names = |found: Value| -> Vec<String> {
        let all = found.as_array().unwrap().iter();
        all.map(|s| s["name"].as_str().unwrap().to_owned()).collect()
    };
    // All that has numbers, but for the times.
    let all = names(rig.call("statistics", json!({"series": [whole]})).unwrap());
    assert!(all.len() > 3 && all.contains(&"VehicleSpeed".to_owned()), "{all:?}");
    assert!(!all.contains(&"time".to_owned()), "{all:?}");
    let some = json!({"series": [format!("{whole}:g{}", group.0), id(speed)]});
    let some = names(rig.call("statistics", some).unwrap());
    assert!(some.len() < all.len(), "{some:?}");
    assert_eq!(some.iter().filter(|name| *name == "VehicleSpeed").count(), 1, "{some:?}");
    let several = json!({"series": [id(speed), id(speed)], "from": 1, "to": 1.05});
    let several = rig.call("samples", several).unwrap();
    assert_eq!(several.as_array().map(Vec::len), Some(2), "{several}");
    // One that is not there is told as ever.
    let why = rig.call("statistics", json!({"series": [whole, "9:9"]})).unwrap_err();
    assert!(why.contains("9:9"), "{why}");

    if !python() {
        return;
    }
    let code = format!(
        "a = series[\"{whole}\"][\"VehicleSpeed\"]\nb = series[\"VehicleSpeed\"]\n\
         c = series[\"decimal_degrees.mf4\"][\"{0}\"]\n\
         assert series[\"{0}\"][\"VehicleSpeed\"] is c\nprint(a is b, b is c, len(series))",
        id(speed)
    );
    let run = json!({"purpose": "Look", "code": code, "series": [whole]});
    let out = rig.allowed("run_python", run).unwrap();
    // The times as well, which nobody wants the mean of.
    let times = rig.app.dataset(file).unwrap().series.iter().filter(|s| s.is_master).count();
    assert!(times > 0);
    let told = format!("True True {}", all.len() + times);
    assert_eq!(out.as_str().unwrap().trim(), told);
    // A series that only the code names is given to it too.
    let code = format!("series[\"{}\"] is series['{whole}']['VehicleSpeed']", id(speed));
    let out = rig.allowed("run_python", json!({"purpose": "Count", "code": code})).unwrap();
    assert_eq!(out.as_str().unwrap().trim(), "True");
    // Who opens the file instead is told of the better way.
    let path = rig.app.file(file).unwrap().path.to_string_lossy().into_owned();
    let code = format!("len(open({path:?}, \"rb\").read()) > 0");
    let out = rig.allowed("run_python", json!({"purpose": "Read", "code": code})).unwrap();
    let out = out.as_str().unwrap();
    assert!(out.starts_with("True\n") && out.contains("is open in the viewer"), "{out}");
}

#[test]
fn python_runs_once_it_is_allowed() {
    if !python() {
        return;
    }
    let mut rig = Rig::new("python", Api::Anthropic);
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let of = id(speed);
    let code = format!(
        "s = series[\"{of}\"]\nprint(s.name, s.unit, len(s.time) == len(s.values))\n\
         open(\"seen.txt\", \"w\").write(\"x\")\nfloat(np.nanmax(s.values))"
    );
    let run = json!({"purpose": "Find the largest", "code": code, "series": [of]});
    // Not allowed, it does not run.
    rig.model(&[("", &[("run_python", run.clone())]), ("Then not.", &[])]);
    rig.say("Largest?");
    assert_eq!(rig.did().last().unwrap().1, Stage::Asks);
    assert_eq!(rig.says(), "Run Python on VehicleSpeed: Find the largest");
    rig.say("Use the tool for that");
    assert!(!rig.scratch().join("seen.txt").exists());
    assert!(rig.sent().contains("The user did not allow this, and says: Use the tool for that"));

    let most = rig.call("statistics", json!({"series": [of]})).unwrap()[0]["max"].as_f64().unwrap();
    let out = rig.allowed("run_python", run).unwrap();
    let out = out.as_str().unwrap();
    assert!(out.starts_with("VehicleSpeed ") && out.contains(" True\n"), "{out}");
    let last = out.lines().nth(1).unwrap();
    assert!((last.parse::<f64>().unwrap() - most).abs() < 1e-3, "{out}: {most}");
    assert!(out.contains("[New files in its folder: seen.txt]"), "{out}");
    assert!(rig.scratch().join("run_1.py").exists());

    // What it wrote is there for the next one; and what goes wrong is told with its line.
    let wrong = json!({"purpose": "Fail", "code": "open('seen.txt')\nx = series['9:9']\n"});
    let why = rig.allowed("run_python", wrong).unwrap_err();
    assert!(why.contains("run_2.py\", line 2") && why.contains("9:9 is not among"), "{why}");
    assert!(!why.contains("<string>"), "{why}");
    let late = json!({"purpose": "Wait", "code": "import time\ntime.sleep(30)", "seconds": 1});
    let why = rig.allowed("run_python", late).unwrap_err();
    assert!(why.contains("stopped after 1 s"), "{why}");
    // A series that is not there is said before the user is asked.
    let none = json!({"purpose": "x", "code": "1", "series": ["9:9"]});
    assert!(rig.call("run_python", none).unwrap_err().contains("nothing with the id 9:9"));

    // Stop ends it at once.
    let long = json!({"purpose": "Wait", "code": "import time\ntime.sleep(30)"});
    rig.app.settings.ai.ask_code = false;
    rig.model(&[("", &[("run_python", long)])]);
    rig.app.ai.input = "Wait".into();
    rig.app.ai.act(Act::Say);
    let since = Instant::now();
    while rig.did().last().unwrap().1 != Stage::Runs || !rig.scratch().join("run_4.py").exists() {
        rig.frame_with(Vec::new());
        assert!(since.elapsed() < Duration::from_secs(20));
    }
    rig.act(Act::Stop);
    assert_eq!(rig.did().last().unwrap().1, Stage::Stopped);
    assert!(since.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_draft_is_written_run_and_saved() {
    let Some(mut rig) = with_examples("draft", Api::OpenAi) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let write = |code: &str| json!({"kind": "highlights", "name": "slow", "why_none_fits": "None finds it", "code": code});
    // What cannot be a script is told before the user is asked anything.
    let why = rig.call("write_script", write("print(1)")).unwrap_err();
    assert!(why.contains("process(series"), "{why}");
    // Which there are the model is told once, if it did not look; and then it is not held back.
    let why = rig.call("write_script", write(STOPS)).unwrap_err();
    assert!(why.contains("Look first") && why.contains("highlights/Standard Tools/peaks"), "{why}");
    assert!(why.contains("What stands beside each") && !why.contains("kpi/"), "{why}");
    let why = rig
        .allowed("write_script", write("NAME = \"A\"\ndef process(series):\nreturn 1\n"))
        .unwrap_err();
    assert!(why.contains("cannot be used as it is") && why.contains("line 5"), "{why}");

    let made = rig.allowed("write_script", write(STOPS)).unwrap();
    let draft = made["script"].as_str().unwrap().to_owned();
    assert!(draft.starts_with("draft:highlights/") && draft.ends_with("/slow"), "{made}");
    assert_eq!(made["settings"].to_string().matches("below").count(), 1, "{made}");
    let script = rig.app.post.script(&draft).unwrap().clone();
    assert!(script.ai.as_ref().is_some_and(|by| by.starts_with("fake, 20")), "{:?}", script.ai);
    // The viewer writes who it is by, and nothing else of it.
    let text = std::fs::read_to_string(rig.app.script_file(&draft)).unwrap();
    assert_eq!(multi_viewer::ai::label::checked(&text), STOPS);

    // Running it is no code that anybody has to allow again; what it makes is marked.
    let found = rig.call("run_script", json!({"script": draft, "on": [id(speed)]})).unwrap();
    let made = result_key(&found["id"]);
    assert_eq!(found["found"][0]["label"], "Slow", "{found}");
    assert!(rig.app.is_by_ai(made.file));

    // Only the last call that wrote it offers to save it.
    let [(entry, button)] = rig.app.ai.last.save[..] else { panic!("{:?}", rig.app.ai.last.save) };
    assert!(matches!(&rig.entries()[entry], Entry::Did(did) if did.returned.contains("below")));
    // Until then it is in no list of scripts, though what it made is there.
    let listed = |rig: &Rig| -> Vec<String> {
        rig.app.scripts_for(speed).iter().map(|s| s.key.clone()).collect()
    };
    assert!(!listed(&rig).is_empty() && listed(&rig).iter().all(|key| !key.contains("slow")));
    // A click saves it, right in the folder of its kind. Nothing is written over there.
    let scripts = rig.folder.join("scripts/highlights");
    std::fs::write(scripts.join("slow.py"), "mine").unwrap();
    std::fs::write(scripts.join("slow_2.py"), "mine too").unwrap();
    rig.click(button.center());
    let read = |name: &str| std::fs::read_to_string(scripts.join(name)).unwrap();
    assert_eq!((read("slow.py").as_str(), read("slow_2.py").as_str()), ("mine", "mine too"));
    // With who wrote it.
    assert_eq!(read("slow_3.py"), text);
    assert!(text.contains("\nAI_GENERATED = \"fake, 20"), "{text}");
    let key = "highlights/slow_3";
    assert!(listed(&rig).iter().any(|listed| listed == key), "{:?}", listed(&rig));
    assert!(rig.app.post.script(key).unwrap().ai.is_some());
    let entries = rig.entries();
    assert!(matches!(&entries[entry], Entry::Did(did) if did.saved.as_deref() == Some(key)));
    assert!(!rig.app.script_file(&draft).exists() && rig.app.post.script(&draft).is_none());
    // What it made is its own now, still marked, and not made again.
    let d = rig.app.result(made.file).unwrap();
    assert_eq!((d.script.as_str(), d.failure.is_none(), d.highlights().len()), (key, true, 1));
    assert!(rig.app.is_by_ai(made.file));
    assert!(rig.app.ai.last.save.is_empty());

    // The model is told, and is understood where it says it the old way.
    let again = rig.call("run_script", json!({"script": draft, "on": [id(speed)]})).unwrap();
    assert_eq!(again["id"], found["id"]);
    assert!(rig.sent().contains(&format!("The user saved your script {draft}: it is {key} now")));
    // What is taken back and had again is of the script as it is now.
    let undo = rig.app.ai.last.undo.iter().map(|u| u.0).next().unwrap();
    rig.act(Act::Undo(undo, true));
    assert!(rig.app.post.results.is_empty());
    rig.act(Act::Undo(undo, true));
    assert_eq!(rig.app.post.results[0].script, key);
    assert!(rig.app.post.results[0].failure.is_none());
}

/// What was found by other means than a script is shown as all else is, and is as much the AI's.
#[test]
fn times_that_are_known_are_marked() {
    let Some(mut rig) = with_examples("marks", Api::Anthropic) else { return };
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    let mark =
        |name: &str, marks: Value| json!({"series": id(speed), "name": name, "marks": marks});
    let marks = json!([
        {"from": 2, "to": 4.5, "label": "Fast \"\\", "note": "Up to\n12 m/s – ü"},
        {"at": 6.25},
    ]);
    let found = rig.call("mark", mark("Hotter than \"A\"", marks)).unwrap();
    assert!(rig.says().starts_with("Mark 2 times of VehicleSpeed"), "{}", rig.says());
    let made = result_key(&found["id"]);
    let d = rig.app.result(made.file).unwrap();
    assert_eq!((d.name.as_str(), d.highlights().len()), ("Hotter than \"A\"", 2));
    assert!(rig.app.is_by_ai(made.file));
    let first = &found["found"][0];
    assert_eq!((&first["at"], &first["label"]), (&json!([2, 4.5]), &json!("Fast \"\\")));
    assert_eq!(first["note"], "Up to\n12 m/s – ü");
    assert_eq!(found["found"][1]["at"], 6.25);
    // At a value it is a point, which has its label beside it.
    let high = json!([{"at": 3, "value": 7.5, "label": "Here"}]);
    let point = rig.call("mark", mark("Point", high)).unwrap();
    let key = result_key(&point["id"]);
    let marks = rig.app.result(key.file).unwrap().highlights().to_vec();
    assert_eq!((marks[0].x, marks[0].y), (Some(Span::At(3.0)), Some(Span::At(7.5))));
    rig.call("remove_results", json!({"results": [point["id"]]})).unwrap();
    assert_eq!(rig.plots(), [[speed]], "it is shown where the marks are");
    // They are no plot of their own, but are understood as that of what they mark.
    rig.call("unplot", json!({"all": true})).unwrap();
    let plotted = rig.call("plot", json!({"series": [found["id"], id(speed)]})).unwrap();
    assert_eq!(plotted["plotted"].as_array().map(Vec::len), Some(1), "{plotted}");
    assert_eq!(rig.plots(), [[speed]]);
    // Others do not take their place, and all of them are taken back like anything else.
    let other = rig.call("mark", mark("Other", json!([{"at": 1}]))).unwrap();
    assert_ne!(other["id"], found["id"]);
    assert_eq!(rig.app.result(made.file).unwrap().highlights().len(), 2);
    let undo = rig.app.ai.last.undo.iter().map(|u| u.0).max().unwrap();
    rig.act(Act::Undo(undo, true));
    assert_eq!(rig.app.post.results.len(), 1);
    for (marks, says) in [
        (json!([]), "from 1 to"),
        (json!([{"from": 3, "to": 1}]), "ends before it begins"),
        (json!([{"label": "Where?"}]), "needs"),
        (json!([{"from": 3}]), "needs"),
        (json!([{"from": 3, "to": 4, "value": 1}]), "goes with \"at\""),
    ] {
        let why = rig.call("mark", mark("Wrong", marks)).unwrap_err();
        assert!(why.contains(says), "{says}: {why}");
    }
}

#[test]
fn drafts_go_with_their_chat() {
    let Some(mut rig) = with_examples("drafts", Api::OpenAi) else { return };
    rig.call("list_scripts", json!({"kind": "kpi"})).unwrap();
    let write = json!({"kind": "kpi", "name": "one", "why_none_fits": "It is one", "code": "NAME = \"One\"\ndef process(series):\n    return {\"One\": 1}\n"});
    let draft = rig.allowed("write_script", write).unwrap()["script"].as_str().unwrap().to_owned();
    let (path, id) =
        (rig.app.script_file(&draft), rig.app.ai.chat.as_ref().unwrap().head.id.clone());
    rig.act(Act::New);
    assert!(path.exists() && rig.app.post.script(&draft).is_some());
    // Of a chat that is read again they can still be saved. That there is no such file any more is
    // said, and the button stays.
    rig.act(Act::Open(id.clone()));
    assert_eq!(rig.app.ai.last.save.len(), 1);
    let entry = rig.app.ai.last.save[0].0;
    let away = path.with_extension("away");
    std::fs::rename(&path, &away).unwrap();
    rig.act(Act::Save(entry));
    let notice = rig.app.notices.last().map(|n| n.text.clone()).unwrap_or_default();
    assert!(notice.starts_with("The script was not saved: "), "{notice}");
    assert_eq!(rig.app.ai.last.save.len(), 1);
    std::fs::rename(&away, &path).unwrap();
    rig.act(Act::Delete(id));
    assert!(!path.exists() && rig.app.post.script(&draft).is_none());
}

#[test]
fn the_user_s_own_tools_are_called() {
    if !python() {
        return;
    }
    let mut rig = Rig::unconnected("own", Api::OpenAi);
    let tools = rig.folder.join("llm/tools");
    std::fs::create_dir_all(&tools).unwrap();
    let part =
        "\"\"\"Looks up a part number.\"\"\"\nfrom _shared import NAMES\n\nNAME = \"Part\"\n\n\
                def run(number: str, year: int = 2026):\n    print(\"looks\")\n    \
                if number not in NAMES:\n        raise KeyError(\"no \" + number)\n    \
                return {\"name\": NAMES[number], \"year\": year}\n";
    std::fs::write(tools.join("part.py"), part).unwrap();
    std::fs::write(tools.join("_shared.py"), "NAMES = {\"7\": \"Axle\"}\n").unwrap();
    std::fs::write(tools.join("broken.py"), "def run(\n").unwrap();
    std::fs::write(tools.join("secret.py"), "def run():\n    return 1\n").unwrap();
    std::fs::write(rig.folder.join("llm/tools.json"), "{\"my_secret\": \"off\"}").unwrap();
    let address = rig.fake.connection(Api::OpenAi).address;
    let server = Some(Server { api: Api::OpenAi, address, ..Server::default() });
    rig.app.settings.ai =
        AiSettings { server, model: "fake".into(), ..rig.app.settings.ai.clone() };
    rig.act(Act::Connect);
    assert!(rig
        .app
        .notices
        .iter()
        .any(|n| n.text.contains("broken.py") && n.text.contains("SyntaxError")));

    let got = rig.allowed("my_part", json!({"number": "7"})).unwrap();
    assert_eq!(got, json!({"name": "Axle", "year": 2026}));
    assert_eq!(rig.says(), "Run your tool Part (number = 7)");
    let sent = rig.fake.asked().last().unwrap().body.to_string();
    assert!(sent.contains("Looks up a part number") && !sent.contains("my_secret"), "{sent}");
    let why = rig.allowed("my_part", json!({"number": "8"})).unwrap_err();
    assert!(why.contains("no 8") && why.contains("part.py"), "{why}");
    let why = rig.call("my_part", json!({"no": "8"})).unwrap_err();
    assert!(why.contains("needs \"number\""), "{why}");
    assert!(rig.call("my_secret", json!({})).unwrap_err().contains("switched this tool off"));
}

#[test]
fn what_is_to_be_remembered_is_shown_and_asked_for() {
    let mut rig = Rig::new("knowledge", Api::Anthropic);
    let file = rig.folder.join("llm/knowledge/signals.md");
    let text = "# Names of signals\n\n- `n_mot` is the speed of the engine";
    let save = json!({"file": "signals.md", "text": text});
    // Whatever the checkboxes say.
    rig.app.settings.ai.ask_code = false;
    rig.model(&[("", &[("save_knowledge", save.clone())]), ("Then not.", &[])]);
    rig.say("n_mot is the speed of the engine");
    assert_eq!(rig.did().last().unwrap().1, Stage::Asks);
    rig.click(rig.app.ai.last.deny.unwrap().center());
    assert!(!file.exists());
    rig.allowed("save_knowledge", save).unwrap();
    rig.allowed("save_knowledge", json!({"file": "signals", "text": "- `p_oil` is the oil"}))
        .unwrap();
    let is = std::fs::read_to_string(&file).unwrap();
    assert_eq!(is, format!("{text}\n\n- `p_oil` is the oil\n"));
    let why = rig.call("save_knowledge", json!({"file": "../x.md", "text": "a"})).unwrap_err();
    assert!(why.contains("is not the name of a file"), "{why}");
    // The next chat knows of it.
    rig.act(Act::New);
    let known = rig.call("read_knowledge", json!({"file": "signals.md"})).unwrap();
    assert!(known.as_str().unwrap().contains("p_oil"));
    let sent = rig.fake.asked().last().unwrap().body.to_string();
    assert!(sent.contains("signals.md") && sent.contains("`n_mot` is the speed of the"), "{sent}");
    // What is in no file by that name is looked up there.
    let found = rig.call("find_series", json!({"query": "N_MOT"})).unwrap();
    assert_eq!(found["knowledge"], json!(["signals.md: - `n_mot` is the speed of the engine"]));
}

#[test]
fn what_is_known_of_the_open_files_comes_with_the_question() {
    for api in Api::ALL {
        let mut rig = Rig::new("given", api);
        let folder = rig.folder.join("llm/knowledge/drives");
        std::fs::create_dir_all(&folder).unwrap();
        // Too long to be told whole when the chat begins.
        let long = "Nothing of note.\n".repeat(200);
        let speed = format!("# Speeds\n\n{long}\n`VehicleSpeed` is smoothed over 5 s first.\n");
        std::fs::write(folder.join("speeds.md"), &speed).unwrap();
        std::fs::write(folder.join("pumps.md"), format!("# Pumps\n\n{long}\n")).unwrap();
        std::fs::write(rig.folder.join("llm/knowledge/oil.md"), format!("# Oil\n\n{long}"))
            .unwrap();
        let notes = |rig: &Rig| -> Vec<String> {
            let all = rig.entries().iter().filter_map(|e| match e {
                Entry::Note(note) => Some(note.text.clone()),
                _ => None,
            });
            all.collect()
        };
        // What it is sent after that is said.
        let sent = |rig: &mut Rig, text: &str| {
            rig.model(&[("So it is.", &[])]);
            rig.say(text);
            rig.fake.asked().last().unwrap().body.to_string()
        };
        let times = |sent: &str| sent.matches("<knowledge file=").count();
        // There is nothing open that it could be about.
        let hello = sent(&mut rig, "Hello");
        assert!(!hello.contains("smoothed over 5 s") && notes(&rig).is_empty());
        // The one that names a series, and after it the other in its folder.
        rig.open("geo/decimal_degrees.mf4");
        let first = sent(&mut rig, "How fast was it?");
        assert!(first.contains("`VehicleSpeed` is smoothed over 5 s first."));
        assert!(
            first.contains("drives/pumps.md\\\">") && !first.contains("oil.md\\\">"),
            "{first}"
        );
        assert_eq!(notes(&rig), ["From the knowledge base: drives/speeds.md, drives/pumps.md"]);
        assert_eq!(times(&first), 2);
        // Once is enough, unless it is another one now.
        assert_eq!((times(&sent(&mut rig, "And now?")), notes(&rig).len()), (2, 1));
        std::fs::write(folder.join("speeds.md"), "`VehicleSpeed` is in miles").unwrap();
        let changed = sent(&mut rig, "And now?");
        assert_eq!((times(&changed), notes(&rig).len()), (3, 2));
        assert!(changed.contains("is in miles"));
    }
}

// --- pictures, what is pointed at, and old settings ----------------------------------------------

impl Rig {
    /// The pictures that the last call returned.
    fn pictures(&self) -> Vec<Vec<u8>> {
        match self.entries().iter().rev().find(|e| matches!(e, Entry::Did(_))) {
            Some(Entry::Did(did)) => did.pictures.clone(),
            _ => Vec::new(),
        }
    }

    /// What a right click there has, and a click on one of it.
    fn pick(&mut self, at: Pos2, name: &str, menu: impl Fn(&App) -> Vec<(String, Rect)>) {
        self.frame_with(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let button = PointerButton::Secondary;
            let modifiers = Modifiers::NONE;
            self.frame_with(vec![Event::PointerButton { pos: at, button, pressed, modifiers }]);
        }
        (0..3).for_each(|_| self.frame_with(Vec::new()));
        let menu = menu(&self.app);
        let (_, item) = menu.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("{menu:?}"));
        self.click(item.center());
    }
}

#[test]
fn the_ai_looks_at_what_is_shown() {
    let Some(mut rig) = with_examples("look", Api::Anthropic) else { return };
    assert!(rig.call("look", json!({})).unwrap_err().contains("nothing is plotted"));
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    // What it plotted itself in the same breath is on it.
    let run = |script: &str| ("run_script", json!({"script": script, "on": [id(speed)]}));
    rig.model(&[
        ("", &[run("highlights/Standard Tools/extremes"), ("look", json!({}))]),
        ("Seen.", &[]),
    ]);
    rig.say("Look at it");
    let of = |rig: &Rig| {
        let pictures = rig.pictures();
        let [png] = &pictures[..] else { panic!("{:?}", rig.returned()) };
        image::load_from_memory(png).unwrap().into_rgb8()
    };
    let plots = of(&rig);
    let long = plots.width().max(plots.height());
    assert!((1000..=1600).contains(&long), "{:?}", plots.dimensions());
    let colours: std::collections::HashSet<_> = plots.pixels().map(|p| p.0).collect();
    assert!(colours.len() > 20, "something is drawn");
    let sent = rig.sent();
    assert!(sent.contains("\"type\":\"image\"") && sent.contains("image/png"));
    // The map, a page and a table, and one plot alone.
    rig.call("show_on_map", json!({"series": [id(speed)]})).unwrap();
    rig.call("look", json!({})).unwrap();
    let map = of(&rig);
    assert_ne!(map.dimensions(), plots.dimensions());
    rig.call(
        run("analysis/Standard Tools/histogram").0,
        run("analysis/Standard Tools/histogram").1,
    )
    .unwrap();
    rig.call("look", json!({"plot": "a1"})).unwrap();
    of(&rig);
    rig.call(run("kpi/Standard Tools/statistics").0, run("kpi/Standard Tools/statistics").1)
        .unwrap();
    rig.call("look", json!({})).unwrap();
    of(&rig);
    assert!(rig.call("look", json!({"plot": "p99"})).unwrap_err().contains("no plot p99"));
}

#[test]
fn a_model_that_only_reads_is_not_told_to_look() {
    let mut rig = Rig::unconnected("blind", Api::OpenAi);
    let list = json!({"data": [{"id": "reads", "capabilities": {"image_input": false}}]});
    rig.fake.models(Answer::whole(200, &list));
    let address = rig.fake.connection(Api::OpenAi).address;
    let server = Some(Server { api: Api::OpenAi, address, ..Server::default() });
    rig.app.settings.ai = AiSettings { server, ..rig.app.settings.ai.clone() };
    rig.act(Act::Connect);
    let model = rig.app.ai.model(&rig.app.settings.ai).unwrap();
    assert_eq!((model.id.as_str(), model.images), ("reads", Some(false)));
    assert!(rig.call("look", json!({})).unwrap_err().contains("cannot be shown pictures"));
    let tools = rig.fake.asked().last().unwrap().body["tools"].to_string();
    assert!(tools.contains("\"samples\"") && !tools.contains("\"look\""), "{tools}");
}

#[test]
fn what_is_written_is_in_a_strip_across_the_foot_of_the_chat() {
    let mut rig = Rig::new("strip", Api::OpenAi);
    let strip = |rig: &Rig| rig.app.ai.last.prompt.unwrap();
    let close = rig.app.ai.last.close.unwrap();
    let one = strip(&rig);
    assert_eq!((one.right(), one.width()), (close.right(), 400.0), "from edge to edge");
    // There is nothing under it.
    assert_eq!(one.bottom(), 900.0);
    // It grows upwards with what is written, but not over all that was said.
    let tall = |rig: &mut Rig, lines: usize| {
        rig.app.ai.input = vec!["a line"; lines].join("\n");
        rig.settle();
        let now = strip(rig);
        assert!((now.left() - one.left()).abs() < 0.5 && (now.right() - one.right()).abs() < 0.5);
        assert_eq!(now.bottom(), one.bottom());
        now.height()
    };
    let [first, second, third] = [1, 2, 3].map(|lines| tall(&mut rig, lines));
    // A field of 40 and a row of 32, with 8 around and between them, as in Carbon's.
    assert!((first - 96.0).abs() < 0.5 && first == one.height(), "{first}");
    assert!(second > first + 10.0 && (third - second - (second - first)).abs() < 1.0);
    let [many, more] = [20, 60].map(|lines| tall(&mut rig, lines));
    assert!(many == more && many < 300.0, "{many} {more}");
}

#[test]
fn the_field_has_a_ring_for_who_gets_there_with_the_keyboard() {
    let mut rig = Rig::new("ring", Api::OpenAi);
    // Whether a line as wide as Carbon's focus is around the field in the next frame.
    let ring = |rig: &mut Rig, events: Vec<Event>| {
        rig.time += 1.0 / 60.0;
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0)));
        let time = Some(rig.time);
        let input = RawInput { screen_rect, time, focused: true, events, ..RawInput::default() };
        let app = &mut rig.app;
        let mut output = rig.ctx.run_ui(input, |ui| app.draw(ui));
        let shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
        let field = rig.app.ai.last.input.unwrap();
        shapes.iter().any(|s| match &s.shape {
            egui::Shape::Rect(r) => r.rect == field && r.stroke.width == 2.0,
            _ => false,
        })
    };
    let typed = |rig: &mut Rig| {
        let before = rig.app.ai.input.len();
        rig.frame_with(vec![Event::Text("a".into())]);
        rig.app.ai.input.len() > before
    };
    let field = rig.app.ai.last.input.unwrap().center();
    rig.click(field);
    assert!(typed(&mut rig) && !ring(&mut rig, Vec::new()), "a click shows it by itself");
    let tab = |pressed| Event::Key {
        key: egui::Key::Tab,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    // Away from it and once round everything else.
    let round = (0..300).any(|_| {
        ring(&mut rig, vec![tab(true)]);
        ring(&mut rig, vec![tab(false)]);
        ring(&mut rig, Vec::new())
    });
    assert!(round && typed(&mut rig), "it is shown where the writing goes");
    rig.click(field);
    assert!(typed(&mut rig) && !ring(&mut rig, Vec::new()));
}

#[test]
fn the_user_points_at_something_and_asks() {
    let mut rig = Rig::new("points", Api::OpenAi);
    let file = rig.open("geo/decimal_degrees.mf4");
    let speed = rig.find(file, "VehicleSpeed");
    rig.app.act(Action::Plot(speed));
    rig.app.act(Action::ShowChat(false));
    rig.settle();
    // From a plot; what the other menus do is the same.
    let plot = rig.app.pane.last.items[0].rows[0].column.center();
    rig.pick(plot, "Ask AI About This", |app| app.pane.last.menu.clone());
    assert_eq!((rig.app.settings.chat_open, rig.app.ai.about.len()), (true, 1));
    rig.app.act(Action::AskAi(vec![MadeOf::File(file), speed.into()]));
    rig.settle();
    assert_eq!(rig.app.ai.last.about.len(), 2, "nothing twice");
    // It is written at once, without a click into the field.
    rig.frame_with(vec![Event::Text("What is this?".into())]);
    assert_eq!(rig.app.ai.input, "What is this?");
    rig.click(rig.app.ai.last.about[1].center());
    assert_eq!(rig.app.ai.about, [speed.into()]);
    rig.model(&[("A speed.", &[])]);
    rig.act(Act::Say);
    let Entry::User { about, text } = &rig.entries()[0] else { panic!() };
    assert_eq!(
        (about.as_slice(), text.as_str()),
        (&["VehicleSpeed".to_owned()][..], "What is this?")
    );
    assert!(rig.sent().contains(&format!("The user points at: {}", id(speed))));
    assert!(rig.app.ai.about.is_empty());
    // What is gone cannot be meant.
    rig.app.act(Action::AskAi(vec![speed.into()]));
    rig.app.act(Action::CloseFile(file));
    rig.settle();
    assert!(rig.app.ai.last.about.is_empty() && rig.app.ai.about.is_empty());
}

#[test]
fn a_chat_that_gets_too_long_goes_on_with_a_summary() {
    let mut rig = Rig::new("long", Api::Anthropic);
    rig.model(&[("Nothing is open.", &[])]);
    rig.say("What is open?");
    rig.fake.answers([
        Answer::error(400, "prompt is too long: 9 tokens > 8 maximum"),
        Answer::reply(Api::Anthropic, "So far nothing was open.", &[]),
        Answer::reply(Api::Anthropic, "Still nothing.", &[]),
    ]);
    rig.say("And now?");
    // The user reads all of it still, and what the model goes on with.
    let notes: Vec<&str> = rig
        .entries()
        .iter()
        .filter_map(|e| match e {
            Entry::Note(note) => Some(note.detail.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(notes, ["So far nothing was open."]);
    assert_eq!(rig.entries().len(), 5);
    let sent = rig.sent();
    assert!(sent.contains("So far nothing was open.") && sent.contains("And now?"), "{sent}");
    // What was answered is left to the summary, but not what they asked.
    assert!(sent.contains("1. What is open?") && !sent.contains("Nothing is open."), "{sent}");
    // It is kept like that.
    let id = rig.app.ai.chat.as_ref().unwrap().head.id.clone();
    let before = rig.entries().to_vec();
    rig.act(Act::New);
    rig.act(Act::Open(id));
    assert_eq!(rig.entries(), before);
    // One that was opened again still knows all that they asked.
    rig.fake.answers([
        Answer::error(400, "prompt is too long: 9 tokens > 8 maximum"),
        Answer::reply(Api::Anthropic, "Nothing was open all the time.", &[]),
        Answer::reply(Api::Anthropic, "Nothing.", &[]),
    ]);
    rig.say("And in the end?");
    let sent = rig.sent();
    for said in ["1. What is open?", "2. And now?", "And in the end?"] {
        assert!(sent.contains(said), "{said}: {sent}");
    }
}
