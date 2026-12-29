//! The loop: a model replies, calls tools, is told what they returned, and replies again, until it
//! has said what it wanted to.
//!
//! An [`Agent`] is of whoever draws the chat, who asks it what is new with [`Agent::poll`] and answers
//! the calls with [`Agent::answer`], in their own time: a person may have to allow one first.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::history::{History, Part, ToolResult};
use crate::provider::{Call, Delta, Error, Model, Provider, Reply, Stop, Stopper, Usage};

/// When to ask before it goes on, and when a chat is too long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// After so many replies with calls in one turn it stops and asks.
    pub rounds: usize,
    /// What part of the tokens that a model takes a chat may fill before it is summed up.
    pub fill: f64,
    /// How long it waits before it tries again for the first time; each time after that twice as long.
    pub wait: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { rounds: 40, fill: 0.8, wait: Duration::from_secs(2) }
    }
}

/// How often it is tried again.
const TRIES: u32 = 5;

/// What is new.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A piece of the reply that is being written.
    Delta(Delta),
    /// What came of the reply does not count, and it begins again.
    Again,
    /// Something is wrong that may pass: it tries again in so many seconds.
    Retrying(Error, u64),
    /// A whole reply. Each of its calls is to be answered.
    Replied { text: String, thinking: String, calls: Vec<Call>, usage: Usage },
    /// The chat has become too long, and what was said is being summed up.
    Summarising,
    /// The model knows only this of what was said before.
    Summarised(String),
    /// What came of [`Agent::aside`].
    Aside(String),
    /// It is a person's turn.
    Finished(Finish),
}

/// Why it is a person's turn.
#[derive(Clone, Debug, PartialEq)]
pub enum Finish {
    Done,
    /// The reply was as long as one may be, and is not whole.
    Length,
    /// It will not answer that, and why if it says so.
    Refused(String),
    Stopped,
    Failed(Error),
    /// It has called tools many times in a row: [`Agent::go_on`] lets it.
    Rounds(usize),
}

/// What it is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It is a person's turn.
    Idle,
    /// The model writes.
    Replying,
    /// Tools have been called, and not all have returned.
    Calling,
}

enum Said {
    Delta(Delta),
    Again,
    Retrying(Error, u64),
    Done(Result<Reply, Error>),
}

/// A reply that is being written.
struct Running {
    stopper: Stopper,
    from: Receiver<Said>,
    /// What of its text has come.
    text: String,
    to: To,
}

/// What a reply is to.
#[derive(Clone)]
enum To {
    /// The person.
    Chat,
    /// It is not for them, but what the chat goes on with.
    Summary(Summing),
    /// [`Agent::aside`]: what the history was before that, and what is taken of the reply.
    Aside(Arc<History>, fn(&Reply) -> Option<String>),
}

#[derive(Clone, Copy)]
struct Summing {
    /// How long that is which is summed up, in characters.
    of: usize,
    /// Whether it was asked for before, and something else came.
    again: bool,
}

struct Calling {
    calls: Vec<Call>,
    results: Vec<Option<ToolResult>>,
}

enum At {
    Idle,
    Replying(Running),
    Calling(Calling),
}

pub struct Agent {
    provider: Provider,
    model: Model,
    history: Arc<History>,
    limits: Limits,
    /// Called whenever there is something new to poll, from another thread.
    wake: Arc<dyn Fn() + Send + Sync>,
    at: At,
    events: VecDeque<Event>,
    /// Of the last reply.
    usage: Usage,
    rounds: usize,
    /// How often in a row a reply did not count.
    unfit: u32,
    /// Whether nothing was said since it was summed up.
    summed_up: bool,
    /// All the person said, in their words. The last of it is what is being answered.
    said: Vec<String>,
    /// What they said while something was asked aside, with the last of it in their words.
    meanwhile: Option<(Vec<Part>, String)>,
}

/// What a chat begins with that goes on after it was summed up.
pub const SUMMARY_BEGINS: &str = "[What was said before this, summed up:]";

const SUM_UP: &str = "You sum up a chat between a user and an assistant that works in a viewer for \
time series and calls tools there, so that the assistant can go on from your summary alone. Say what \
the user wants, what was found, with the numbers, names and ids that are still needed, what was \
changed in the viewer, which scripts were written, and what is left to do. Leave out what is done \
with. Write no more than is needed, and nothing but the summary.";

/// This comes after the chat, which ends with a question more often than not: a model may answer that
/// if it is the last thing it reads.
const NOW: &str =
    "The chat ends here. Do not go on with it, do not answer what is asked in it, and \
call no tool. Write the summary of it now.";

const NOT_THAT: &str =
    "What you wrote before was no summary, but went on with the chat. Begin with \
what the user wants, and then say what was found.";

/// Whether a reply can be what a chat of so many characters goes on with.
fn is_summary(reply: &Reply, of: usize) -> bool {
    let text = reply.text.trim();
    // Some write a call as text where they have no tools.
    let calls = ["<invoke", "<tool_call", "<function", "<|"].iter().any(|tag| text.contains(tag));
    reply.calls.is_empty()
        && !text.is_empty()
        && !calls
        && text.chars().count() >= (of / 40).min(300)
}

/// What the person said, for a chat that goes on without it: as a list, each in their words. Where
/// that is much, the first and the latest.
fn in_their_words(said: &[String]) -> String {
    const EACH: usize = 500;
    const ALL: usize = 8_000;
    let line = |(n, text): (usize, &String)| {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut short: String = text.chars().take(EACH).collect();
        if short.len() < text.len() {
            short.push('…');
        }
        format!("{}. {short}", n + 1)
    };
    let mut lines: Vec<String> = said.iter().enumerate().map(line).collect();
    let mut room = ALL;
    let fit = lines.iter().rev().take_while(|line| {
        let fits = line.len() <= room;
        room = room.saturating_sub(line.len());
        fits
    });
    let left_out = lines.len() - fit.count();
    if left_out > 1 {
        lines.splice(1..left_out, ["…".to_owned()]);
    }
    lines.join("\n")
}

impl Agent {
    pub fn new(
        provider: Provider,
        model: Model,
        mut history: History,
        limits: Limits,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Agent {
        // One that was saved may have ended in the midst of its calls.
        let open = history.unanswered();
        if !open.is_empty() {
            let result = |id| failed(id, "The viewer was closed before this was done.");
            history.returned(&open.into_iter().map(result).collect::<Vec<_>>());
        }
        Agent {
            provider,
            model,
            history: Arc::new(history),
            limits,
            wake,
            at: At::Idle,
            events: VecDeque::new(),
            usage: Usage::default(),
            rounds: 0,
            unfit: 0,
            summed_up: false,
            said: Vec::new(),
            meanwhile: None,
        }
    }

    /// What the person said in a chat that was saved.
    pub fn said_before(&mut self, said: Vec<String>) {
        self.said = said;
    }

    pub fn state(&self) -> State {
        match &self.at {
            At::Idle => State::Idle,
            At::Replying(_) if self.is_aside() && self.meanwhile.is_none() => State::Idle,
            At::Replying(_) => State::Replying,
            At::Calling(_) => State::Calling,
        }
    }

    /// Whether something is asked aside.
    pub fn is_aside(&self) -> bool {
        matches!(&self.at, At::Replying(Running { to: To::Aside(..), .. }))
    }

    pub fn history(&self) -> &History {
        match &self.at {
            At::Replying(Running { to: To::Aside(before, _), .. }) => before,
            _ => &self.history,
        }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    /// Have another model reply from now on, or the same over another connection of the same API.
    pub fn change(&mut self, provider: Provider, model: Model) {
        if provider.api() == self.history.api() {
            (self.provider, self.model) = (provider, model);
        }
    }

    /// How much of what the model takes the chat fills: 0 to 1, if the server says how much that is.
    pub fn filled(&self) -> Option<f64> {
        let all = self.model.context? as f64;
        Some(((self.usage.read + self.usage.written) as f64 / all).min(1.0))
    }

    /// What a person says: the model replies to it. `last` is what of it they wrote themselves.
    pub fn say(&mut self, parts: &[Part], last: &str) {
        if self.is_aside() && self.meanwhile.is_none() {
            self.meanwhile = Some((parts.to_vec(), last.to_owned()));
            return;
        }
        self.stop();
        Arc::make_mut(&mut self.history).say(parts);
        self.said.push(last.trim().to_owned());
        self.rounds = 0;
        self.summed_up = false;
        self.next();
    }

    /// Ask the model something that is no matter of the person's, as what the chat could be called.
    /// `take` says what of the reply is the answer, which is told by [`Event::Aside`]. It is still
    /// the person's turn meanwhile; what they say is said after it.
    ///
    /// Question and answer stay in the history, unlike anything else that is not for the person. Many
    /// a server at home has only the last chat in mind, and only as long as each request goes on from
    /// the one before: after a question that is then left out, or one in a history of its own, it
    /// reads all of the chat again, for half a minute. If there is no answer they are left out all
    /// the same.
    pub fn aside(&mut self, question: &str, take: fn(&Reply) -> Option<String>) {
        if !matches!(self.at, At::Idle) || self.history.is_empty() {
            return;
        }
        let before = self.history.clone();
        Arc::make_mut(&mut self.history).say(&[Part::Text(question.to_owned())]);
        self.run(self.history.clone(), To::Aside(before, take));
    }

    /// Nothing is asked aside any more, and there is no answer.
    fn unask(&mut self) {
        if !self.is_aside() {
            return;
        }
        if let At::Replying(running) = std::mem::replace(&mut self.at, At::Idle) {
            running.stopper.stop();
            if let To::Aside(before, _) = running.to {
                self.history = before;
            }
        }
    }

    /// What the person said while something was asked aside is said now.
    fn after_aside(&mut self) {
        if let Some((parts, last)) = self.meanwhile.take() {
            self.say(&parts, &last);
        }
    }

    /// Have it try again after something failed, or go on after many rounds.
    pub fn go_on(&mut self) {
        if matches!(self.at, At::Idle) && !self.history.is_empty() {
            self.rounds = 0;
            self.next();
        }
    }

    /// What a tool returned that was called.
    pub fn answer(&mut self, result: ToolResult) {
        let At::Calling(calling) = &mut self.at else { return };
        let Some(at) = calling.calls.iter().position(|call| call.id == result.id) else { return };
        calling.results[at].get_or_insert(result);
        if calling.results.iter().any(Option::is_none) {
            return;
        }
        self.returned();
        if self.rounds >= self.limits.rounds {
            self.events.push_back(Event::Finished(Finish::Rounds(self.rounds)));
            (self.wake)();
        } else {
            self.next();
        }
    }

    /// Tell the model what the tools returned. A call without an answer was stopped.
    fn returned(&mut self) {
        let At::Calling(calling) = std::mem::replace(&mut self.at, At::Idle) else { return };
        let all = calling.calls.into_iter().zip(calling.results);
        let results = all.map(|(call, result)| {
            result.unwrap_or_else(|| failed(call.id, "The user stopped this before it was done."))
        });
        Arc::make_mut(&mut self.history).returned(&results.collect::<Vec<_>>());
    }

    /// Stop whatever it is at. What it wrote until then stays said.
    pub fn stop(&mut self) {
        self.unask();
        match (std::mem::replace(&mut self.at, At::Idle), self.meanwhile.take()) {
            (At::Idle, None) => return,
            (At::Idle, Some((parts, last))) => {
                Arc::make_mut(&mut self.history).say(&parts);
                self.said.push(last.trim().to_owned());
            }
            (At::Replying(running), _) => {
                running.stopper.stop();
                if matches!(running.to, To::Chat) {
                    Arc::make_mut(&mut self.history).cut_short(&running.text);
                }
            }
            (calling @ At::Calling(_), _) => {
                self.at = calling;
                self.returned();
            }
        }
        self.events.push_back(Event::Finished(Finish::Stopped));
    }

    /// The next reply, once there is room for it.
    fn next(&mut self) {
        let full = self.filled().is_some_and(|part| part >= self.limits.fill);
        if full && !self.summed_up {
            self.sum_up(false);
        } else {
            self.run(self.history.clone(), To::Chat);
        }
    }

    /// So many characters fill a share of what the model takes, at about three to a token.
    fn room(&self, share: f64) -> usize {
        (self.model.context.unwrap_or(64_000) as f64 * share * 3.0) as usize
    }

    fn sum_up(&mut self, again: bool) {
        // With room for the summary.
        let all = self.history.transcript(self.room(0.5));
        let of = all.chars().count();
        let once_more = if again { format!("\n\n{NOT_THAT}") } else { String::new() };
        let mut history = History::new(self.history.api(), SUM_UP, &[]);
        history.say(&[Part::Text(format!("<chat>\n{all}\n</chat>\n\n{NOW}{once_more}"))]);
        self.events.push_back(Event::Summarising);
        self.run(Arc::new(history), To::Summary(Summing { of, again }));
    }

    fn run(&mut self, history: Arc<History>, to: To) {
        let (says, from) = channel();
        let stopper = Stopper::default();
        let job = Job {
            provider: self.provider.clone(),
            model: self.model.clone(),
            history,
            wait: self.limits.wait,
            stopper: stopper.clone(),
            to: says,
            wake: self.wake.clone(),
        };
        self.at = At::Replying(Running { stopper, from, text: String::new(), to });
        let thread = std::thread::Builder::new().name("llm".to_owned());
        let (says, wake) = (job.to.clone(), job.wake.clone());
        let work = move || {
            // A panic is a bug, and must not leave anybody waiting for a reply for ever.
            if catch_unwind(AssertUnwindSafe(|| job.run())).is_err() {
                let error = Error::Broken("something failed that should not (a bug)".to_owned());
                let _ = says.send(Said::Done(Err(error)));
                wake();
            }
        };
        if let Err(e) = thread.spawn(work) {
            if self.is_aside() {
                return self.unask();
            }
            self.at = At::Idle;
            let error = Error::Broken(format!("no thread for it: {e}"));
            self.events.push_back(Event::Finished(Finish::Failed(error)));
        }
    }

    /// What is new since the last time.
    pub fn poll(&mut self) -> Vec<Event> {
        while let At::Replying(running) = &mut self.at {
            let Ok(said) = running.from.try_recv() else { break };
            match said {
                Said::Delta(delta) => {
                    if let Delta::Text(text) = &delta {
                        running.text.push_str(text);
                    }
                    if matches!(running.to, To::Chat) {
                        self.events.push_back(Event::Delta(delta));
                    }
                }
                Said::Again => {
                    running.text.clear();
                    if matches!(running.to, To::Chat) {
                        self.events.push_back(Event::Again);
                    }
                }
                // Nobody waits for that.
                Said::Retrying(..) if matches!(running.to, To::Aside(..)) => {
                    self.unask();
                    self.after_aside();
                }
                Said::Retrying(why, seconds) => {
                    self.events.push_back(Event::Retrying(why, seconds));
                }
                Said::Done(done) => {
                    let to = running.to.clone();
                    self.at = At::Idle;
                    match done {
                        Ok(reply) => match to {
                            To::Chat => self.replied(reply),
                            To::Aside(before, take) => {
                                let whole = reply.calls.is_empty() && reply.stop == Stop::Done;
                                match take(&reply).filter(|_| whole) {
                                    Some(answer) => {
                                        Arc::make_mut(&mut self.history).reply(&reply);
                                        self.usage = reply.usage;
                                        self.events.push_back(Event::Aside(answer));
                                    }
                                    None => self.history = before,
                                }
                                self.after_aside();
                            }
                            To::Summary(asked) if is_summary(&reply, asked.of) => {
                                self.summed(reply.text.trim());
                            }
                            To::Summary(asked) if !asked.again => self.sum_up(true),
                            // It goes on with the end of the chat as it was, rather than with
                            // nothing.
                            To::Summary(_) => {
                                let end = self.history.transcript(self.room(0.2));
                                self.summed(&format!(
                                    "There is no summary. The chat ended so:\n{end}"
                                ));
                            }
                        },
                        Err(e) => match to {
                            To::Aside(before, _) => {
                                self.history = before;
                                self.after_aside();
                            }
                            To::Chat if matches!(e, Error::TooLong(_)) && !self.summed_up => {
                                self.sum_up(false);
                            }
                            _ => self.events.push_back(Event::Finished(Finish::Failed(e))),
                        },
                    }
                }
            }
        }
        self.events.drain(..).collect()
    }

    fn summed(&mut self, text: &str) {
        self.events.push_back(Event::Summarised(text.to_owned()));
        let mut history = self.history.afresh();
        // What they asked is not left to the summary, which may leave it out.
        let said = match self.said.split_last() {
            None => String::new(),
            Some((last, before)) => {
                let before = match before {
                    [] => String::new(),
                    all => {
                        format!("\n\nThe user said before, in this order:\n{}", in_their_words(all))
                    }
                };
                format!("{before}\n\nThe last message of the user was:\n{last}")
            }
        };
        history.say(&[Part::Text(format!(
            "{SUMMARY_BEGINS}\n{text}{said}\n\nGo on from there, without repeating what is done."
        ))]);
        self.history = Arc::new(history);
        self.usage = Usage::default();
        self.summed_up = true;
        self.next();
    }

    fn replied(&mut self, reply: Reply) {
        self.usage = reply.usage;
        if reply.stop == Stop::Unfit {
            self.unfit += 1;
            if self.unfit <= 3 {
                self.events.push_back(Event::Again);
                self.next();
            } else {
                let error = Error::Broken("its calls do not fit what the tools take".to_owned());
                self.events.push_back(Event::Finished(Finish::Failed(error)));
            }
            return;
        }
        self.unfit = 0;
        let history = Arc::make_mut(&mut self.history);
        let whole = match &reply.stop {
            Stop::Refused(_) => false,
            // What it was calling may be cut off as well.
            Stop::Length => reply.calls.is_empty() && !reply.text.is_empty(),
            _ => true,
        };
        if whole {
            history.reply(&reply);
        } else if reply.stop == Stop::Length {
            history.cut_short(&reply.text);
        }
        let Reply { text, thinking, mut calls, stop, usage, .. } = reply;
        if stop != Stop::Tools {
            calls.clear();
        }
        self.events.push_back(Event::Replied { text, thinking, calls: calls.clone(), usage });
        let finish = match stop {
            Stop::Tools if !calls.is_empty() => {
                self.rounds += 1;
                let results = calls.iter().map(|_| None).collect();
                self.at = At::Calling(Calling { calls, results });
                return;
            }
            Stop::Paused => return self.next(),
            Stop::Refused(why) => Finish::Refused(why),
            Stop::Length => Finish::Length,
            _ => Finish::Done,
        };
        self.events.push_back(Event::Finished(finish));
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        if let At::Replying(running) = &self.at {
            running.stopper.stop();
        }
    }
}

fn failed(id: String, why: &str) -> ToolResult {
    ToolResult { id, parts: vec![Part::Text(why.to_owned())], failed: true }
}

/// A reply as another thread waits for it.
struct Job {
    provider: Provider,
    model: Model,
    history: Arc<History>,
    wait: Duration,
    stopper: Stopper,
    to: Sender<Said>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Job {
    fn tell(&self, said: Said) {
        if self.to.send(said).is_err() {
            // Nobody waits for it any more.
            self.stopper.stop();
        }
        (self.wake)();
    }

    fn run(self) {
        let mut tries = 0;
        let done = loop {
            let mut any = false;
            let mut on = |delta| {
                any = true;
                self.tell(Said::Delta(delta));
            };
            let reply = self.provider.reply(&self.model, &self.history, &self.stopper, &mut on);
            let Err(error) = &reply else { break reply };
            let cut = any && matches!(error, Error::Broken(_));
            if !(error.passes() || cut) || tries == TRIES || self.stopper.is_stopped() {
                break reply;
            }
            if any {
                self.tell(Said::Again);
            }
            let wait = self.wait * 2u32.pow(tries);
            tries += 1;
            self.tell(Said::Retrying(error.clone(), wait.as_secs()));
            let until = Instant::now() + wait;
            while Instant::now() < until && !self.stopper.is_stopped() {
                std::thread::sleep(Duration::from_millis(50).min(wait));
            }
        };
        self.tell(Said::Done(done));
    }
}
