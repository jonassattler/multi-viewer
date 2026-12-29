//! Whole chats, over both APIs, with a server that says what it was given to.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use llm::fake::{Answer, Asked, Fake};
use llm::{
    Agent, Api, Call, Connection, Delta, Error, Event, Finish, History, Limits, Model, Part,
    Provider, Reply, State, Stopper, ToolResult, ToolSpec, SUMMARY_BEGINS,
};
use serde_json::{json, Value};

const BOTH: [Api; 2] = Api::ALL;

fn tools() -> Vec<ToolSpec> {
    let input = json!({"type": "object", "properties": {"series": {"type": "string"}}});
    vec![ToolSpec { name: "look".into(), description: "Looks at a series.".into(), input }]
}

fn limits() -> Limits {
    Limits { wait: Duration::from_millis(1), ..Limits::default() }
}

fn agent(fake: &Fake, api: Api, limits: Limits) -> Agent {
    let model = Model { context: Some(100_000), ..Model::called("fake") };
    let history = History::new(api, "Be brief.", &tools());
    Agent::new(Provider::new(fake.connection(api)), model, history, limits, Arc::new(|| {}))
}

fn text(text: &str) -> [Part; 1] {
    [Part::Text(text.to_owned())]
}

/// All events until it is somebody else's turn.
fn wait(agent: &mut Agent) -> Vec<Event> {
    let start = Instant::now();
    let mut all = Vec::new();
    loop {
        all.extend(agent.poll());
        if agent.state() != State::Replying {
            all.extend(agent.poll());
            return all;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{all:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn finish(events: &[Event]) -> &Finish {
    match events.last() {
        Some(Event::Finished(finish)) => finish,
        other => panic!("{other:?} of {events:?}"),
    }
}

fn calls(events: &[Event]) -> Vec<Call> {
    let of = |e: &Event| match e {
        Event::Replied { calls, .. } => Some(calls.clone()),
        _ => None,
    };
    events.iter().find_map(of).expect("a reply")
}

fn done(call: &Call, says: &str) -> ToolResult {
    ToolResult { id: call.id.clone(), parts: text(says).to_vec(), failed: false }
}

#[test]
fn the_streams_of_a_real_server_are_read() {
    let streams = [
        (Api::OpenAi, include_str!("streams/openai.sse")),
        (Api::Anthropic, include_str!("streams/anthropic.sse")),
    ];
    for (api, stream) in streams {
        let fake = Fake::new().unwrap();
        fake.answers([Answer::recorded(stream)]);
        let mut history = History::new(api, "", &tools());
        history.say(&text("Where is the speed above 50?"));
        let (mut thought, mut input) = (String::new(), 0);
        let reply = Provider::new(fake.connection(api))
            .reply(&Model::called("m"), &history, &Stopper::default(), &mut |delta| match delta {
                Delta::Thinking(text) => thought.push_str(&text),
                Delta::CallInput(n) => input += n,
                _ => {}
            })
            .unwrap();
        assert_eq!(reply.calls.len(), 1, "{api:?}");
        let with = reply.calls[0].input.as_ref().unwrap();
        assert_eq!(*with, json!({"series": "VehicleSpeed", "above": 50}));
        assert!(!reply.calls[0].id.is_empty() && !reply.calls[0].name.is_empty());
        assert_eq!(reply.stop, llm::Stop::Tools);
        assert!(thought.starts_with("The user") && thought == reply.thinking, "{thought}");
        assert!(input > 10 && reply.usage.read == 207 && reply.usage.written > 50);
        // What it thought goes back as it came.
        let kept = match api {
            Api::OpenAi => reply.message["reasoning_content"].clone(),
            Api::Anthropic => reply.message["content"][0]["thinking"].clone(),
        };
        assert_eq!(kept, thought);
        if api == Api::Anthropic {
            assert_eq!(reply.message["content"][0]["signature"], "");
        }
    }
}

#[test]
fn it_calls_tools_until_it_has_said_all() {
    for api in BOTH {
        let fake = Fake::new().unwrap();
        let two = [("look", json!({"series": "a"})), ("look", json!({"series": "b"}))];
        fake.answers([
            Answer::reply(api, "I look.", &two),
            Answer::reply(api, "Both are flat.", &[]),
        ]);
        let mut agent = agent(&fake, api, limits());
        agent.say(&text("How are they?"), "How are they?");
        let events = wait(&mut agent);
        assert_eq!(agent.state(), State::Calling);
        let calls = calls(&events);
        assert_eq!(
            calls.iter().map(|c| c.input.clone().unwrap()).collect::<Vec<_>>(),
            [json!({"series": "a"}), json!({"series": "b"})]
        );
        let said: String = events
            .iter()
            .filter_map(|e| match e {
                Event::Delta(Delta::Text(text)) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(said, "I look.");
        // In any order: the model gets them in its own, and all at once.
        agent.answer(done(&calls[1], "flat b"));
        assert_eq!(agent.state(), State::Calling);
        agent.answer(done(&calls[0], "flat a"));
        let events = wait(&mut agent);
        assert_eq!(*finish(&events), Finish::Done);
        assert_eq!(agent.state(), State::Idle);

        let asked = fake.asked();
        assert_eq!(asked.len(), 2);
        let path = if api == Api::OpenAi { "/v1/chat/completions" } else { "/v1/messages" };
        assert!(asked.iter().all(|a| a.path == path && a.method == "POST"));
        let key = match api {
            Api::OpenAi => asked[0].header("authorization") == Some("Bearer key"),
            Api::Anthropic => {
                asked[0].header("x-api-key") == Some("key")
                    && asked[0].header("anthropic-version") == Some("2026-10-21")
            }
        };
        assert!(key, "{:?}", asked[0].headers);
        // What was sent before is sent again as it was, and only more after it.
        let [first, second] = [0, 1].map(|i| asked[i].body["messages"].as_array().unwrap());
        assert_eq!(second[..first.len()], first[..]);
        assert_eq!(asked[0].body["tools"], asked[1].body["tools"]);
        assert_eq!(asked[0].body["system"], asked[1].body["system"]);
        let results = &second[first.len() + 1..];
        let says: Vec<Value> = match api {
            Api::OpenAi => results.iter().map(|m| m["content"].clone()).collect(),
            Api::Anthropic => {
                assert_eq!(results.len(), 1);
                let blocks = results[0]["content"].as_array().unwrap();
                blocks.iter().map(|b| b["content"][0]["text"].clone()).collect()
            }
        };
        assert_eq!(says, ["flat a", "flat b"]);
    }
}

#[test]
fn what_a_server_does_not_know_is_left_out() {
    for (api, says, field) in [
        (Api::Anthropic, "thinking: adaptive is not supported on this model", "thinking"),
        (Api::Anthropic, "output_config: Extra inputs are not permitted", "output_config"),
        (Api::Anthropic, "cache_control: Extra inputs are not permitted", "cache_control"),
        (Api::OpenAi, "Unrecognized request argument: stream_options", "stream_options"),
    ] {
        let fake = Fake::new().unwrap();
        fake.answers([Answer::error(400, says), Answer::reply(api, "Hello.", &[])]);
        fake.answers([Answer::reply(api, "Hello again.", &[])]);
        let mut agent = agent(&fake, api, limits());
        for _ in 0..2 {
            agent.say(&text("Hi"), "Hi");
            assert_eq!(*finish(&wait(&mut agent)), Finish::Done);
        }
        let has: Vec<bool> = fake.asked().iter().map(|a| a.body.get(field).is_some()).collect();
        assert_eq!(has, [true, false, false], "{field}: asked once, and remembered");
    }
    // Anything else is told as it is.
    let fake = Fake::new().unwrap();
    fake.answers([Answer::error(400, "no such model")]);
    let mut agent = agent(&fake, Api::OpenAi, limits());
    agent.say(&text("Hi"), "Hi");
    let refused = Error::Refused { status: 400, message: "no such model".into() };
    assert_eq!(*finish(&wait(&mut agent)), Finish::Failed(refused));
}

#[test]
fn a_model_that_takes_no_pictures_is_sent_none() {
    for (api, status) in [(Api::OpenAi, 500), (Api::Anthropic, 400), (Api::OpenAi, 404)] {
        let fake = Fake::new().unwrap();
        fake.answers([
            Answer::reply(api, "", &[("look", json!({}))]),
            Answer::error(status, "image input is not supported"),
            Answer::reply(api, "I cannot see it.", &[]),
            Answer::reply(api, "No.", &[]),
        ]);
        let mut agent = agent(&fake, api, limits());
        agent.say(&text("Look"), "Look");
        let call = calls(&wait(&mut agent)).remove(0);
        let parts = vec![Part::Text("a plot".into()), Part::Image(vec![1, 2, 3])];
        agent.answer(ToolResult { id: call.id, parts, failed: false });
        assert_eq!(*finish(&wait(&mut agent)), Finish::Done);
        agent.say(&text("And now?"), "And now?");
        assert_eq!(*finish(&wait(&mut agent)), Finish::Done);
        let sent: Vec<String> = fake.asked().iter().map(|a| a.body.to_string()).collect();
        let has = |i: usize| sent[i].contains("AQID");
        assert_eq!([has(1), has(2), has(3)], [true, false, false], "{api:?}");
        assert!(sent[3].contains("a plot") && sent[3].contains("which this model cannot be shown"));
        // The history has it, for one that does.
        assert!(serde_json::to_string(agent.history()).unwrap().contains("AQID"));
    }
}

#[test]
fn it_tries_again_what_may_pass() {
    for api in BOTH {
        let fake = Fake::new().unwrap();
        // The second one ends in the midst.
        let mut cut = Answer::reply(api, "Hel", &[]);
        cut.pieces.truncate(3);
        fake.answers([Answer::error(529, "busy"), cut, Answer::reply(api, "Hello.", &[])]);
        let mut agent = agent(&fake, api, limits());
        agent.say(&text("Hi"), "Hi");
        let events = wait(&mut agent);
        assert_eq!(*finish(&events), Finish::Done);
        let retries: Vec<&Error> = events
            .iter()
            .filter_map(|e| match e {
                Event::Retrying(why, _) => Some(why),
                _ => None,
            })
            .collect();
        assert!(matches!(retries[..], [Error::Refused { status: 529, .. }, Error::Broken(_)]));
        assert!(events.contains(&Event::Again), "what had come of it does not count");
        assert_eq!(agent.history().messages().len(), 2);

        // Not for ever, and it can be tried by hand after.
        fake.answers(vec![Answer::error(429, "slow down"); 6]);
        agent.say(&text("And now?"), "And now?");
        let events = wait(&mut agent);
        let Finish::Failed(e) = finish(&events) else { panic!("{events:?}") };
        assert_eq!(e.to_string(), "the server answered with 429: slow down");
        fake.answers([Answer::reply(api, "Now.", &[])]);
        agent.go_on();
        assert_eq!(*finish(&wait(&mut agent)), Finish::Done);
        assert_eq!(agent.history().messages().len(), 4);
    }
}

#[test]
fn it_stops_at_once() {
    for api in BOTH {
        let fake = Fake::new().unwrap();
        let slow = Answer::reply(api, "Hello there.", &[]).slowly(Duration::from_millis(300));
        fake.answers([slow, Answer::reply(api, "", &[("look", json!({}))])]);
        let mut agent = agent(&fake, api, limits());
        agent.say(&text("Hi"), "Hi");
        let mut said = Vec::new();
        while !said.iter().any(|e| matches!(e, Event::Delta(_))) {
            said.extend(agent.poll());
            std::thread::sleep(Duration::from_millis(1));
        }
        let start = Instant::now();
        agent.stop();
        assert!(start.elapsed() < Duration::from_millis(100));
        assert_eq!(agent.state(), State::Idle);
        assert_eq!(*finish(&agent.poll()), Finish::Stopped);
        // What it had said stays said.
        assert_eq!(agent.history().messages().last().unwrap()["role"], "assistant");

        // While a tool is at work: the model is told that it was stopped.
        agent.say(&text("Look"), "Look");
        let call = calls(&wait(&mut agent)).remove(0);
        agent.stop();
        agent.answer(done(&call, "too late"));
        assert_eq!(agent.state(), State::Idle);
        let last = agent.history().messages().last().unwrap().to_string();
        assert!(last.contains("The user stopped this"), "{last}");
        assert!(agent.history().unanswered().is_empty());
    }
}

#[test]
fn it_asks_before_it_goes_on_for_ever() {
    let api = Api::Anthropic;
    let fake = Fake::new().unwrap();
    fake.answers(vec![Answer::reply(api, "", &[("look", json!({}))]); 3]);
    let mut agent = agent(&fake, api, Limits { rounds: 2, ..limits() });
    agent.say(&text("Look"), "Look");
    for _ in 0..2 {
        // The same answer has the same id each time here, and only one call is open.
        let call = calls(&wait(&mut agent)).remove(0);
        agent.answer(done(&call, "nothing"));
    }
    assert_eq!(*finish(&agent.poll()), Finish::Rounds(2));
    assert_eq!(agent.state(), State::Idle);
    agent.go_on();
    wait(&mut agent);
    assert_eq!(agent.state(), State::Calling);
}

#[test]
fn a_chat_that_is_too_long_is_summed_up() {
    for api in BOTH {
        let fake = Fake::new().unwrap();
        fake.answers([
            Answer::reply(api, "", &[("look", json!({}))]),
            Answer::error(400, "prompt is too long: 9 tokens > 8 maximum"),
            Answer::reply(api, "The speed was looked at: it is flat.", &[]),
            Answer::reply(api, "It is flat.", &[]),
        ]);
        let mut agent = agent(&fake, api, limits());
        agent.say(&text("Is the speed flat? [the viewer: …]"), "Is the speed flat?");
        let call = calls(&wait(&mut agent)).remove(0);
        agent.answer(done(&call, "flat"));
        let events = wait(&mut agent);
        assert_eq!(*finish(&events), Finish::Done);
        assert!(events.contains(&Event::Summarising));
        let summary = "The speed was looked at: it is flat.".to_owned();
        assert!(events.contains(&Event::Summarised(summary)));
        let asked = fake.asked();
        assert!(asked[2].body.get("tools").is_none());
        let all = asked[2].body["messages"].to_string();
        assert!(all.contains("Assistant called: look {}") && all.contains("Tool returned: flat"));
        // It goes on from that alone, with the tools it had.
        let messages = agent.history().messages();
        assert_eq!(messages.len(), 2);
        let first = messages[0].to_string();
        assert!(first.contains(SUMMARY_BEGINS) && first.contains("Is the speed flat?"), "{first}");
        assert_eq!(asked[3].body["tools"], asked[0].body["tools"]);

        // Before it is too long, where the server says how much the model takes.
        let mut limits = limits();
        limits.fill = 0.001;
        fake.answers([
            Answer::reply(api, "One.", &[]),
            Answer::reply(api, "So far: one.", &[]),
            Answer::reply(api, "Two.", &[]),
        ]);
        let mut agent = self::agent(&fake, api, limits);
        agent.say(&text("1"), "1");
        assert!(!wait(&mut agent).contains(&Event::Summarising));
        agent.say(&text("2"), "2");
        let events = wait(&mut agent);
        assert!(events.contains(&Event::Summarising) && *finish(&events) == Finish::Done);
    }
}

#[test]
fn what_is_no_summary_is_not_taken_for_one() {
    for api in BOTH {
        let fake = Fake::new().unwrap();
        let long = "The speed is flat. ".repeat(600);
        let good = "They want to know about the speed, which is flat everywhere. ".repeat(6);
        let mut limits = limits();
        limits.fill = 0.001;
        let mut agent = agent(&fake, api, limits);
        // It goes on with the chat instead, as text or with a call: it is asked once more.
        fake.answers([
            Answer::reply(api, &long, &[]),
            Answer::reply(api, "I'll look for that. <invoke name=\"look\"></invoke>", &[]),
            Answer::reply(api, &good, &[]),
            Answer::reply(api, "Yes.", &[]),
        ]);
        agent.said_before(vec!["What is the first?".into(), "And the second?".into()]);
        agent.say(&text("How is the speed?"), "How is the speed?");
        wait(&mut agent);
        agent.say(&text("Is the voltage all right?"), "Is the voltage all right?");
        let events = wait(&mut agent);
        assert_eq!(*finish(&events), Finish::Done);
        assert!(events.contains(&Event::Summarised(good.trim().to_owned())), "{events:?}");
        let asked = fake.asked();
        let told = |n: usize| {
            let all = asked[n].body["messages"].as_array().unwrap();
            let last = &all.last().unwrap()["content"];
            last.as_str().or(last[0]["text"].as_str()).unwrap().to_owned()
        };
        // What is to be done stands after the question that the chat ends with.
        let (first, again) = (told(1), told(2));
        let at = |text: &str, of: &str| text.find(of).unwrap_or_else(|| panic!("{of}: {text}"));
        assert!(
            at(&first, "Is the voltage all right?") < at(&first, "Write the summary of it now")
        );
        assert!(!first.contains("was no summary") && again.contains("was no summary"));
        // What the user said before is not left to the summary.
        let goes_on = told(3);
        let said = ["1. What is the first?", "2. And the second?", "3. How is the speed?"];
        assert!(at(&goes_on, said[0]) < at(&goes_on, said[1]), "{goes_on}");
        assert!(at(&goes_on, said[2]) < at(&goes_on, "Is the voltage all right?"), "{goes_on}");

        // Where there is none at all, it goes on with the end of the chat.
        fake.answers([
            Answer::reply(api, "", &[]),
            Answer::reply(api, "Sure!", &[]),
            Answer::reply(api, "Yes.", &[]),
        ]);
        agent.say(&text("Really?"), "Really?");
        let events = wait(&mut agent);
        assert_eq!(*finish(&events), Finish::Done);
        let summary = events.iter().find_map(|e| match e {
            Event::Summarised(text) => Some(text.as_str()),
            _ => None,
        });
        let summary = summary.expect("it goes on all the same");
        assert!(summary.starts_with("There is no summary") && summary.ends_with("User: Really?"));
    }
}

#[test]
fn a_refusal_and_a_reply_that_is_cut_off_are_told() {
    let fake = Fake::new().unwrap();
    let ends = |why: Value| {
        Answer::events([
            json!({"type": "content_block_start", "index": 0,
                "content_block": {"type": "text", "text": "Well"}}),
            json!({"type": "message_delta", "delta": why, "usage": {"output_tokens": 1}}),
        ])
    };
    fake.answers([
        ends(json!({"stop_reason": "refusal", "stop_details": {"category": "cyber"}})),
        ends(json!({"stop_reason": "max_tokens"})),
        ends(json!({"stop_reason": "schema_enforcement_failed"})),
        ends(json!({"stop_reason": "pause_turn"})),
        ends(json!({"stop_reason": "end_turn"})),
    ]);
    let mut agent = agent(&fake, Api::Anthropic, limits());
    let say = |agent: &mut Agent| {
        agent.say(&text("Go"), "Go");
        finish(&wait(agent)).clone()
    };
    assert_eq!(say(&mut agent), Finish::Refused("cyber".into()));
    assert_eq!(agent.history().messages().len(), 1, "what it refused with is not kept");
    assert_eq!(say(&mut agent), Finish::Length);
    // One that does not count, one after which the server goes on, and the end.
    assert_eq!(say(&mut agent), Finish::Done);
    let roles: Vec<Value> = agent.history().messages().iter().map(|m| m["role"].clone()).collect();
    assert_eq!(roles, ["user", "user", "assistant", "user", "assistant", "assistant"]);
}

#[test]
fn input_that_is_no_json_is_told_and_not_sent_back() {
    let fake = Fake::new().unwrap();
    let call = json!({"index": 0, "function": {"name": "look", "arguments": "{\"series\": "}});
    let delta =
        |delta: Value, why: Value| json!({"choices": [{"delta": delta, "finish_reason": why}]});
    fake.answers([Answer::events([
        delta(json!({"tool_calls": [call]}), json!(null)),
        delta(json!({}), json!("stop")),
    ])]);
    let mut agent = agent(&fake, Api::OpenAi, limits());
    agent.say(&text("Go"), "Go");
    let calls = calls(&wait(&mut agent));
    assert_eq!(calls[0].input, Err("{\"series\": ".to_owned()));
    assert_eq!(calls[0].id, "call_0", "a call without an id gets one");
    let sent = &agent.history().messages()[1]["tool_calls"][0]["function"]["arguments"];
    assert!(serde_json::from_str::<Value>(sent.as_str().unwrap()).is_ok());
}

/// A server that remembers what it wrote can find it again only where it is the same to the letter.
#[test]
fn a_call_goes_back_as_it_was_written() {
    let written = r#"{"what": "Größe", "series": ["b", "a"],  "from": 1.50, "code": "x\u003d1"}"#;
    let fake = Fake::new().unwrap();
    let delta =
        |delta: Value, why: Value| json!({"choices": [{"delta": delta, "finish_reason": why}]});
    let call = json!({"index": 0, "id": "a", "function": {"name": "look", "arguments": written}});
    fake.answers([Answer::events([
        delta(json!({"tool_calls": [call]}), json!(null)),
        delta(json!({}), json!("tool_calls")),
    ])]);
    let mut openai = agent(&fake, Api::OpenAi, limits());
    openai.say(&text("Go"), "Go");
    assert_eq!(calls(&wait(&mut openai))[0].input.as_ref().unwrap()["code"], "x=1");
    let sent = &openai.history().messages()[1]["tool_calls"][0]["function"]["arguments"];
    assert_eq!(sent, written);
    // Over the other API it is no text, and its fields are in the order they came in.
    let input: Value = serde_json::from_str(written).unwrap();
    fake.answers([Answer::reply(Api::Anthropic, "", &[("look", input)])]);
    let mut anthropic = agent(&fake, Api::Anthropic, limits());
    anthropic.say(&text("Go"), "Go");
    wait(&mut anthropic);
    let sent = anthropic.history().messages()[1].to_string();
    let at = ["what", "series", "from", "code"].map(|field| sent.find(&format!("\"{field}\":")));
    assert!(at.is_sorted() && at[0].is_some(), "{sent}");
}

/// What is asked aside is no matter of the person's, and the chat goes on from it: each request begins
/// with all of the one before, which is all that some servers remember.
#[test]
fn something_is_asked_aside() {
    let take = |reply: &Reply| Some(reply.text.clone()).filter(|text| text != "No idea");
    for api in BOTH {
        let fake = Fake::new().unwrap();
        fake.answers([Answer::reply(api, "At 3 s.", &[])]);
        fake.aside("What is it called?", Answer::reply(api, "Peaks", &[]));
        let mut agent = agent(&fake, api, limits());
        agent.aside("What is it called?", take);
        assert!(!agent.is_aside(), "nothing was said yet");
        agent.say(&text("Where?"), "Where?");
        wait(&mut agent);
        let before = agent.history().clone();
        agent.aside("What is it called?", take);
        // It is still their turn, and what they say comes after it.
        assert_eq!((agent.state(), agent.is_aside()), (State::Idle, true));
        assert_eq!(*agent.history(), before, "it is not to be kept without an answer");
        fake.answers([Answer::reply(api, "At 5 s.", &[])]);
        agent.say(&text("And then?"), "And then?");
        assert_eq!(agent.state(), State::Replying);
        let events = wait(&mut agent);
        assert_eq!((&events[0], finish(&events)), (&Event::Aside("Peaks".into()), &Finish::Done));
        let messages = |asked: &Asked| asked.body["messages"].as_array().unwrap().clone();
        let (chat, aside) = (fake.asked(), fake.asked_aside());
        assert!(messages(&aside[0]).starts_with(&messages(&chat[0])));
        assert!(messages(&chat[1]).starts_with(&messages(&aside[0])));
        assert_eq!(chat[0].body["tools"], aside[0].body["tools"]);
        assert_eq!(agent.history().messages().len(), 6);

        // Where nothing comes of it, it was never asked.
        let before = agent.history().clone();
        for nothing in [
            Answer::reply(api, "No idea", &[]),
            Answer::reply(api, "Peaks", &[("look", json!({}))]),
            Answer::error(400, "too odd"),
            Answer::error(529, "busy"),
        ] {
            fake.aside("What is it called?", nothing);
            agent.aside("What is it called?", take);
            let start = Instant::now();
            while agent.is_aside() {
                assert_eq!(agent.poll(), []);
                assert!(start.elapsed() < Duration::from_secs(20));
            }
            assert_eq!((agent.poll(), agent.history()), (vec![], &before));
        }

        // Stopped while they wait for it, what they said is there, and nothing of what it was asked.
        let slow = Answer::reply(api, "Peaks", &[]).slowly(Duration::from_secs(5));
        fake.aside("What is it called?", slow);
        agent.aside("What is it called?", take);
        agent.say(&text("Never mind"), "Never mind");
        agent.stop();
        assert_eq!(agent.poll(), [Event::Finished(Finish::Stopped)]);
        assert_eq!((agent.state(), agent.is_aside()), (State::Idle, false));
        assert_eq!(agent.history().messages().len(), before.messages().len() + 1);
        assert!(agent.history().messages().last().unwrap().to_string().contains("Never mind"));
    }
}

#[test]
fn a_chat_that_was_saved_goes_on() {
    for api in BOTH {
        let fake = Fake::new().unwrap();
        fake.answers([Answer::reply(api, "", &[("look", json!({}))])]);
        let mut first = agent(&fake, api, limits());
        first.say(&text("Look"), "Look");
        wait(&mut first);
        // The viewer is closed while a tool is at work.
        let saved = serde_json::to_string(first.history()).unwrap();
        drop(first);
        let history: History = serde_json::from_str(&saved).unwrap();
        fake.answers([Answer::reply(api, "Again.", &[])]);
        let provider = Provider::new(fake.connection(api));
        let woken = Arc::new(AtomicUsize::new(0));
        let count = woken.clone();
        let wake = Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let mut agent = Agent::new(provider, Model::called("fake"), history, limits(), wake);
        agent.say(&text("Well?"), "Well?");
        assert_eq!(*finish(&wait(&mut agent)), Finish::Done);
        assert!(woken.load(Ordering::Relaxed) > 0);
        let sent = fake.asked().pop().unwrap().body["messages"].to_string();
        assert!(sent.contains("The viewer was closed before this was done."));
    }
}

#[test]
fn a_connection_that_cannot_be_used_says_why() {
    let fake = Fake::new().unwrap();
    let models = |connection: Connection| Provider::new(connection).models();
    let here = fake.connection(Api::OpenAi);
    let found = models(here.clone()).unwrap();
    assert_eq!(found, [Model { context: Some(100_000), ..Model::called("fake") }]);

    fake.models(Answer::error(401, "invalid x-api-key"));
    let e = models(here.clone()).unwrap_err();
    assert_eq!(e.to_string(), "the server does not accept the API key: invalid x-api-key");
    fake.models(Answer { kind: "text/html", ..Answer::whole(200, &json!("<html>")) });
    assert!(matches!(models(here.clone()), Err(Error::Broken(_))));
    let nobody = Connection { address: "http://127.0.0.1:1".into(), ..here.clone() };
    let e = models(nobody).unwrap_err().to_string();
    assert_eq!(e, "127.0.0.1 cannot be reached: nothing answers there");
    let wrong = Connection { address: "127.0.0.1:1".into(), ..here };
    assert!(matches!(models(wrong), Err(Error::Address(_))));
}

/// Whatever answers instead of a model, or loses half of what one says, it is an error or a reply.
#[test]
fn a_stream_with_anything_in_it_is_no_panic() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    // What there may be where something else is meant.
    let values = [
        "null",
        "-1",
        "1e300",
        "18446744073709551615",
        "\"\"",
        "[]",
        "{}",
        "true",
        "[[[]]]",
        "\"\\ud83d\"",
        "\"text\"",
        "\"tool_use\"",
    ];
    let mut replies = 0;
    for (api, stream) in BOTH
        .into_iter()
        .zip([include_str!("streams/openai.sse"), include_str!("streams/anthropic.sse")])
    {
        let fake = Fake::new().unwrap();
        let provider = Provider::new(fake.connection(api));
        let history = History::new(api, "Be brief.", &tools());
        for _ in 0..120 {
            let mut lines: Vec<String> = stream.lines().map(str::to_owned).collect();
            for _ in 0..=random(4) {
                let at = random(lines.len());
                match random(5) {
                    0 => {
                        lines.remove(at);
                    }
                    1 => {
                        let line = lines[random(lines.len())].clone();
                        lines.insert(at, line);
                    }
                    2 => lines.truncate(at + 1),
                    // One value is another one.
                    _ => {
                        let line = &lines[at];
                        let colons: Vec<usize> =
                            line.match_indices("\":").map(|m| m.0 + 2).collect();
                        if colons.is_empty() {
                            continue;
                        }
                        let from = colons[random(colons.len())];
                        let mut rest =
                            serde_json::Deserializer::from_str(&line[from..]).into_iter();
                        let value: Option<Result<Value, _>> = rest.next();
                        if !matches!(value, Some(Ok(_))) {
                            continue;
                        }
                        let to = from + rest.byte_offset();
                        let value = values[random(values.len())];
                        lines[at] = format!("{}{value}{}", &line[..from], &line[to..]);
                    }
                }
                if lines.is_empty() {
                    break;
                }
            }
            fake.answers([Answer::recorded(&(lines.join("\n") + "\n\n"))]);
            let stopper = Stopper::default();
            let reply = provider.reply(&Model::called("fake"), &history, &stopper, &mut |_| {});
            replies += usize::from(reply.is_ok());
        }
    }
    assert!((20..240).contains(&replies), "{replies}");
}

#[test]
fn a_thread_that_fails_is_no_reply_that_is_waited_for_for_ever() {
    let fake = Fake::new().unwrap();
    fake.answers([Answer::reply(Api::OpenAi, "Hello.", &[])]);
    let failed = Arc::new(AtomicUsize::new(0));
    let once = failed.clone();
    // The only thing of others that is called on that thread.
    let wake = move || {
        let there = std::thread::current().name() == Some("llm");
        assert!(!there || once.fetch_add(1, Ordering::SeqCst) > 0, "a bug");
    };
    let history = History::new(Api::OpenAi, "Be brief.", &tools());
    let provider = Provider::new(fake.connection(Api::OpenAi));
    let mut agent = Agent::new(provider, Model::called("fake"), history, limits(), Arc::new(wake));
    agent.say(&text("Hi"), "Hi");
    let events = wait(&mut agent);
    assert!(failed.load(Ordering::SeqCst) > 0);
    assert!(matches!(finish(&events), Finish::Failed(Error::Broken(_))), "{events:?}");
}
