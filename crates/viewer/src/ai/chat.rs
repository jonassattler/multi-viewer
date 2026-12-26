//! A chat: what was said and done in it, and what goes on in it now.
//!
//! The model is on the other side of an [`Agent`], which is asked in every frame what is new. The
//! tools it calls are run here, one after the other in the order they were called: those that have
//! to be allowed wait for the user, and those that take long are asked in every frame whether they
//! are done. Nothing here draws; that is [`super::pane`]'s.

use llm::{Agent, Call, Delta, Event, Finish, History, Part, State, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::knowledge::{Given, Open};
use super::store::{self, By, Head, Kept};
use super::title;
use super::tools::{self, code, read, Called, Input, Kind, Later, Returned, Rule, Step};
use super::undo::Turns;
use crate::app::App;
use crate::{i18n, tr};

/// Something in a chat, as the user sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Entry {
    /// What the user said, and what they pointed at with it.
    User { text: String, about: Vec<String> },
    /// What the model thought, or a summary of that.
    Thought(String),
    /// What it said, which is Markdown.
    Said(String),
    /// What it did, or wants to.
    Did(Box<Did>),
    /// What the viewer says of the chat.
    Note(Note),
}

impl Entry {
    pub fn note(text: impl Into<String>) -> Entry {
        Entry::Note(Note { text: text.into(), ..Note::default() })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub text: String,
    /// More of it, for those who want to know.
    pub detail: String,
    pub error: bool,
    /// Whether the user can have it go on.
    #[serde(skip)]
    pub goes_on: Option<&'static str>,
}

/// A tool that was called.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Did {
    pub call: String,
    pub tool: String,
    /// What it does, in the user's words.
    pub says: String,
    pub kind: Kind,
    pub input: Value,
    pub stage: Stage,
    /// What it returned, or why it returned nothing.
    #[serde(default)]
    pub returned: String,
    /// The script that the user saved the draft as which it wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<String>,
    /// The PNGs it returned.
    #[serde(skip)]
    pub pictures: Vec<Vec<u8>>,
}

impl Did {
    /// The key of the draft it wrote in this chat, if it did.
    pub fn draft(&self, chat: &str) -> Option<String> {
        let wrote = self.tool == code::WRITE_SCRIPT && self.stage == Stage::Done;
        wrote.then(|| code::draft_of(chat, &Input(&self.input)))?
    }

    /// What the user is asked, where that is what it does.
    pub fn question(&self) -> Option<Question> {
        (self.tool == ASK).then(|| {
            let input = Input(&self.input);
            Question {
                text: input.text("question").unwrap_or_default(),
                options: input.texts("options"),
                several: input.flag("several").unwrap_or_default(),
            }
        })
    }
}

/// The tool that asks the user something.
pub const ASK: &str = "ask_user";

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub text: String,
    pub options: Vec<String>,
    /// Whether more than one of them can be picked.
    pub several: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    /// Others are before it.
    Waits,
    /// The user has to allow it, or to answer it.
    Asks,
    Runs,
    Done,
    Failed,
    /// The user did not allow it.
    Denied,
    /// The user stopped it.
    Stopped,
}

impl Stage {
    pub fn is_over(self) -> bool {
        !matches!(self, Stage::Waits | Stage::Asks | Stage::Runs)
    }
}

/// What the user says to a tool that asks.
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    Allow,
    /// With a reason, or none.
    Deny(String),
    /// To a question.
    Answer(String),
}

#[derive(Default)]
pub struct Chat {
    pub head: Head,
    pub entries: Vec<Entry>,
    agent: Option<Agent>,
    /// What the model knows of a chat that was opened again, until something is said in it.
    kept: Option<History>,
    /// What the tool that runs is at.
    later: Option<Later>,
    /// So many entries at the end are of a reply that is still being written.
    writing: usize,
    /// The tool that the model writes the call of.
    pub preparing: Option<String>,
    /// Why nothing comes at the moment.
    pub waits: Option<String>,
    /// What was open in the viewer when it was told last.
    told: String,
    /// What it has of the knowledge base.
    given: Given,
    /// Whether something was said or done that is not in its file.
    changed: bool,
    /// How often the model was asked what the chat could be called.
    asked_for_name: u32,
    /// What it changed of what is seen, to be taken back.
    pub turns: Turns,
    /// What the user is asked about before it is taken back: more was changed since.
    pub undoes: Option<usize>,
    /// What the user said before that which they took back since the model was told last.
    undone: Vec<String>,
    /// The drafts they saved since then, and what each is now.
    saved: Vec<(String, String)>,
}

impl Chat {
    /// One in which nothing was said yet.
    pub fn new(id: String) -> Chat {
        Chat { head: Head { id, ..Head::default() }, ..Chat::default() }
    }

    /// One that was kept.
    pub fn opened(head: Head, kept: Kept) -> Chat {
        let mut entries = kept.entries;
        for entry in &mut entries {
            if let Entry::Did(did) = entry {
                if !did.stage.is_over() {
                    did.stage = Stage::Stopped;
                }
            }
        }
        Chat { head, entries, kept: kept.history, ..Chat::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether the model writes, or a tool is not done.
    pub fn at_work(&self) -> bool {
        self.agent.as_ref().is_some_and(|a| a.state() != State::Idle)
    }

    /// The tool that waits for the user.
    pub fn asking(&self) -> Option<&Did> {
        self.entries.iter().rev().find_map(|e| match e {
            Entry::Did(did) if did.stage == Stage::Asks => Some(did.as_ref()),
            _ => None,
        })
    }

    /// How full of it the model is, 0 to 1, where that is known.
    pub fn filled(&self) -> Option<f64> {
        self.agent.as_ref().and_then(Agent::filled).filter(|part| *part > 0.0)
    }

    /// The history as it is to be kept, if there is one.
    pub fn history(&self) -> Option<&History> {
        self.agent.as_ref().map(Agent::history).or(self.kept.as_ref())
    }

    /// Whether something was said since this was asked last, and nothing goes on now.
    pub fn to_keep(&mut self) -> bool {
        !self.at_work() && std::mem::take(&mut self.changed)
    }

    /// Whether the model is asked what it could be called. The user can go on meanwhile.
    pub fn seeks_name(&self) -> bool {
        self.agent.as_ref().is_some_and(Agent::is_aside)
    }

    pub fn kept(&self) -> Kept {
        Kept { entries: self.entries.clone(), history: self.history().cloned() }
    }

    /// Have another model go on with it, if it speaks the same API.
    pub fn change(&mut self, provider: llm::Provider, model: llm::Model) {
        if let Some(agent) = &mut self.agent {
            agent.change(provider, model);
        }
    }

    fn note(&mut self, note: Note) {
        self.entries.push(Entry::Note(note));
        self.changed = true;
    }

    fn fail(&mut self, text: impl Into<String>) {
        self.note(Note { text: text.into(), error: true, ..Note::default() });
    }

    /// What the user says, with what they pointed at: `about` for them, and `ids` for the model.
    pub fn say(
        &mut self,
        app: &App,
        text: &str,
        about: Vec<String>,
        ids: &[String],
        wake: impl Fn() + Send + Sync + 'static,
    ) {
        let text = text.trim();
        if self.head.title.is_empty() {
            self.head.title = title::first_line(text).unwrap_or_else(|| tr!("ai-chat").to_owned());
            self.head.provisional = true;
        }
        self.entries.push(Entry::User { text: text.to_owned(), about });
        self.changed = true;
        let Some((provider, model)) = app.ai.provider(&app.settings.ai) else {
            return self.fail(tr!("ai-no-connection"));
        };
        let context = model.context;
        if self.agent.is_none() {
            let history = match self.kept.take() {
                Some(kept) if kept.api() != provider.api() => {
                    let was = kept.api().label();
                    self.kept = Some(kept);
                    return self.fail(tr!("ai-other-api", was = was));
                }
                Some(kept) => kept,
                None => match super::prompt::begin(app, provider.api()) {
                    Ok((history, given)) => {
                        self.given = given;
                        history
                    }
                    Err(why) => return self.fail(why),
                },
            };
            let wake = std::sync::Arc::new(wake);
            let mut agent = Agent::new(provider, model, history, app.ai.limits, wake);
            // All but what is said now.
            let said = self.entries.iter().filter_map(|entry| match entry {
                Entry::User { text, .. } => Some(text.clone()),
                _ => None,
            });
            let mut said: Vec<String> = said.collect();
            said.pop();
            agent.said_before(said);
            self.agent = Some(agent);
        } else {
            self.change(provider, model);
        }
        let mut said = String::new();
        let state = i18n::in_english(|| tools::state(app).to_string());
        if state != self.told {
            said.push_str(&format!("<viewer>\n{state}\n</viewer>\n\n"));
            self.told = state;
        }
        let new = self.given.more(&app.settings.ai.folder(), &Open::of(app), context);
        said.push_str(&new.text);
        if !new.files.is_empty() {
            // The user sees what it goes by, as they do with all that it looks up itself.
            let files = new.files.join(i18n::between());
            self.note(Note { text: tr!("ai-given", files = files), ..Note::default() });
        }
        for of in std::mem::take(&mut self.undone) {
            said.push_str(&format!(
                "The user took back what you changed after they said: {of}\n\n"
            ));
        }
        for (draft, script) in std::mem::take(&mut self.saved) {
            said.push_str(&format!("The user saved your script {draft}: it is {script} now.\n\n"));
        }
        if !ids.is_empty() {
            said.push_str(&format!("The user points at: {}\n\n", ids.join(", ")));
        }
        said.push_str(text);
        if let Some(agent) = &mut self.agent {
            agent.say(&[Part::Text(said)], text);
        }
    }

    /// Have it go on after many calls, or try again after a failure.
    pub fn go_on(&mut self, app: &App) {
        if let Some((provider, model)) = app.ai.provider(&app.settings.ai) {
            self.change(provider, model);
        }
        if let Some(agent) = &mut self.agent {
            self.entries.iter_mut().for_each(|e| {
                if let Entry::Note(note) = e {
                    note.goes_on = None;
                }
            });
            agent.go_on();
        }
    }

    /// Stop whatever goes on.
    pub fn stop(&mut self, app: &mut App) {
        if let Some(stop) = self.later.take().and_then(|later| later.stop) {
            stop(app);
        }
        if let Some(at) = self.next().and_then(|i| self.said_before(i)) {
            self.turns.end(at, app);
        }
        for entry in &mut self.entries {
            if let Entry::Did(did) = entry {
                if !did.stage.is_over() {
                    did.stage = Stage::Stopped;
                }
            }
        }
        if let Some(agent) = &mut self.agent {
            agent.stop();
        }
    }

    /// Take in what is new, and do what is to be done. Whether there was anything.
    pub fn work(&mut self, app: &mut App) -> bool {
        let mut any = false;
        loop {
            let news = self.agent.as_mut().map(Agent::poll).unwrap_or_default();
            let mut more = !news.is_empty();
            for event in news {
                self.hear(app, event);
            }
            more |= self.run(app);
            if !more {
                return any;
            }
            any = true;
        }
    }

    /// The entries of the reply that is being written go: it is whole now, or begins again.
    fn unwrite(&mut self) {
        self.entries.truncate(self.entries.len() - self.writing);
        self.writing = 0;
        self.preparing = None;
    }

    fn write(&mut self, piece: &str, thought: bool) {
        let last = self.entries.last_mut().filter(|_| self.writing > 0);
        match (last, thought) {
            (Some(Entry::Said(text)), false) | (Some(Entry::Thought(text)), true) => {
                text.push_str(piece);
            }
            _ => {
                let piece = piece.to_owned();
                self.entries.push(if thought { Entry::Thought(piece) } else { Entry::Said(piece) });
                self.writing += 1;
            }
        }
    }

    fn hear(&mut self, app: &App, event: Event) {
        self.waits = None;
        self.changed = true;
        match event {
            Event::Delta(Delta::Text(text)) => self.write(&text, false),
            Event::Delta(Delta::Thinking(text)) => self.write(&text, true),
            Event::Delta(Delta::Call(name)) => self.preparing = Some(name),
            Event::Delta(Delta::CallInput(_)) => {}
            Event::Again => self.unwrite(),
            Event::Retrying(why, seconds) => {
                self.waits = Some(tr!("ai-retrying", why = capital(&why), seconds = seconds));
            }
            Event::Replied { text, thinking, calls, .. } => {
                self.unwrite();
                if !thinking.trim().is_empty() {
                    self.entries.push(Entry::Thought(thinking.trim().to_owned()));
                }
                if !text.trim().is_empty() {
                    self.entries.push(Entry::Said(text.trim().to_owned()));
                }
                self.entries.extend(calls.into_iter().map(|c| Entry::Did(Box::new(did(app, c)))));
            }
            Event::Summarising => {
                self.waits = Some(tr!("ai-summing-up").to_owned());
            }
            Event::Summarised(detail) => {
                let text = tr!("ai-summed-up").to_owned();
                self.told.clear();
                self.given.forget();
                self.note(Note { text, detail, ..Note::default() });
            }
            Event::Aside(title) => _ = self.head.call(&title, By::Model),
            Event::Finished(why) => self.finished(why),
        }
    }

    fn finished(&mut self, why: Finish) {
        self.preparing = None;
        self.writing = 0;
        let (text, error, goes_on) = match why {
            Finish::Done => {
                if matches!(self.entries.last(), Some(Entry::User { .. } | Entry::Thought(_))) {
                    self.note(Note { text: tr!("ai-silent").into(), ..Note::default() });
                } else if self.head.provisional && self.asked_for_name < title::TRIES {
                    self.asked_for_name += 1;
                    if let Some(agent) = &mut self.agent {
                        agent.aside(title::QUESTION, title::of);
                    }
                }
                return;
            }
            Finish::Length => (tr!("ai-cut-off").into(), false, Some(tr!("ai-go-on"))),
            Finish::Refused(why) => {
                let text = match why.is_empty() {
                    true => tr!("ai-refused").to_owned(),
                    false => tr!("ai-refused-why", why = why),
                };
                (text, true, None)
            }
            Finish::Stopped => (tr!("ai-stopped").into(), false, None),
            Finish::Failed(e) => (format!("{}.", capital(&e)), true, Some(tr!("ai-again"))),
            Finish::Rounds(n) => (tr!("ai-rounds", n = n), false, Some(tr!("ai-go-on"))),
        };
        self.note(Note { text, error, goes_on, detail: String::new() });
    }

    /// The first tool that was called and is not done.
    fn next(&self) -> Option<usize> {
        let open = |e: &Entry| matches!(e, Entry::Did(did) if !did.stage.is_over());
        self.entries.iter().position(open)
    }

    fn at(&mut self, i: usize) -> &mut Did {
        match &mut self.entries[i] {
            Entry::Did(did) => did,
            _ => unreachable!("found as one"),
        }
    }

    /// The last thing the user said before an entry.
    pub fn said_before(&self, i: usize) -> Option<usize> {
        self.entries[..i].iter().rposition(|e| matches!(e, Entry::User { .. }))
    }

    /// Take back what was changed after something the user said, or have it again. Where something
    /// was changed since that would go as well, the user is asked first, unless they are `sure`.
    pub fn undo(&mut self, app: &mut App, at: usize, sure: bool) {
        if self.at_work() {
            return;
        }
        if !sure && self.turns.changed_since(at, app) {
            self.undoes = Some(at);
            return;
        }
        self.undoes = None;
        let Some(undone) = self.turns.turn(at, app) else { return };
        let Some(Entry::User { text, .. }) = self.entries.get(at) else { return };
        match undone {
            true => self.undone.push(text.clone()),
            false => self.undone.retain(|of| of != text),
        }
    }

    /// The call that wrote a draft last, if the user did not save that yet: its place, and the key of
    /// the draft.
    pub fn unsaved(&self, i: usize) -> Option<String> {
        let wrote = |i: usize| match &self.entries[i] {
            Entry::Did(did) if did.saved.is_none() => did.draft(&self.head.id),
            _ => None,
        };
        let draft = wrote(i)?;
        let later = (i + 1..self.entries.len()).any(|i| wrote(i).as_ref() == Some(&draft));
        (!later).then_some(draft)
    }

    /// The drafts of it that the user saved, and what each is now.
    pub fn all_saved(&self) -> Vec<(String, String)> {
        let saved = |e: &Entry| match e {
            Entry::Did(did) => Some((did.draft(&self.head.id)?, did.saved.clone()?)),
            _ => None,
        };
        self.entries.iter().filter_map(saved).collect()
    }

    /// The user saved the draft that an entry wrote.
    pub fn was_saved(&mut self, i: usize, draft: String, script: String) {
        if let Some(Entry::Did(did)) = self.entries.get_mut(i) {
            did.saved = Some(script.clone());
        }
        self.turns.renamed(&draft, &script);
        self.saved.push((draft, script));
        self.changed = true;
    }

    /// Go on with the tools that were called. Whether anything came of it.
    fn run(&mut self, app: &mut App) -> bool {
        let Some(i) = self.next() else { return false };
        match self.at(i).stage {
            Stage::Waits => {
                let did = self.at(i);
                match asks(app, did).and_then(|ask| self.looked(app, i).map(|()| ask)) {
                    Err(why) => self.returned(app, i, Err(why)),
                    Ok(true) => self.at(i).stage = Stage::Asks,
                    Ok(false) => self.start(i, app),
                }
                true
            }
            Stage::Runs => {
                let Some(later) = &mut self.later else {
                    self.returned(app, i, Err("It was not done.".to_owned()));
                    return true;
                };
                let Some(done) = i18n::in_english(|| (later.poll)(app)) else { return false };
                self.later = None;
                self.returned(app, i, done);
                true
            }
            _ => false,
        }
    }

    fn start(&mut self, i: usize, app: &mut App) {
        let changes = matches!(self.at(i).kind, Kind::Ui | Kind::Code);
        if let Some(at) = self.said_before(i).filter(|_| changes) {
            self.turns.begin(at, app);
        }
        app.ai.current.clone_from(&self.head.id);
        let did = self.at(i);
        did.stage = Stage::Runs;
        // The model is told all in English, by the names its tools have for things.
        let done = i18n::in_english(|| {
            Called::of(app, &did.tool).and_then(|tool| tool.run(app, &did.input))
        });
        match done {
            Ok(Step::Done(done)) => self.returned(app, i, Ok(done)),
            Ok(Step::Later(later)) => self.later = Some(later),
            Err(why) => self.returned(app, i, Err(why)),
        }
    }

    /// What the user says to the tool that asks.
    pub fn decide(&mut self, app: &mut App, decision: Decision) {
        let Some(i) = self.next().filter(|&i| self.at(i).stage == Stage::Asks) else { return };
        self.changed = true;
        match decision {
            Decision::Allow if self.at(i).tool != ASK => self.start(i, app),
            Decision::Allow => {}
            Decision::Answer(text) => self.returned(app, i, Ok(text.into())),
            Decision::Deny(why) => {
                let said = match why.trim() {
                    "" => "The user did not allow this. Do not try to do the same in another way: \
                           say what is left undone, or ask what they would rather have."
                        .to_owned(),
                    why => format!("The user did not allow this, and says: {why}"),
                };
                self.answer(i, Stage::Denied, Returned::from(said));
            }
        }
    }

    fn returned(&mut self, app: &App, i: usize, done: Result<Returned, String>) {
        if let Some(at) = self.said_before(i) {
            self.turns.end(at, app);
        }
        match done {
            Ok(done) => self.answer(i, Stage::Done, done),
            Err(why) => self.answer(i, Stage::Failed, Returned::from(why)),
        }
    }

    fn answer(&mut self, i: usize, stage: Stage, done: Returned) {
        self.changed = true;
        let did = self.at(i);
        did.stage = stage;
        did.returned.clone_from(&done.text);
        did.pictures.clone_from(&done.pictures);
        let id = did.call.clone();
        let mut parts = vec![Part::Text(done.text)];
        if let Some(agent) = &mut self.agent {
            // One that takes only text is not sent what it would refuse.
            if agent.model().images != Some(false) {
                parts.extend(done.pictures.into_iter().map(Part::Image));
            }
            agent.answer(ToolResult { id, parts, failed: stage != Stage::Done });
        }
    }
}

impl Chat {
    /// Before the first script of a kind is written in a chat, the model has to have seen which there
    /// are: once it is told, and then it is its own to say that none of them fits.
    fn looked(&self, app: &App, i: usize) -> Result<(), String> {
        let of = |did: &Did| code::kind_of(&Input(&did.input)).ok();
        let Entry::Did(now) = &self.entries[i] else { return Ok(()) };
        let Some(kind) = of(now).filter(|_| now.tool == code::WRITE_SCRIPT) else { return Ok(()) };
        let mut before = self.entries[..i].iter().filter_map(|e| match e {
            Entry::Did(did) => Some(did),
            _ => None,
        });
        let knows = before.any(|did| match did.tool.as_str() {
            read::LIST_SCRIPTS => did.stage == Stage::Done && of(did) == Some(kind),
            code::WRITE_SCRIPT if of(did) == Some(kind) => {
                did.stage == Stage::Done || did.returned.contains(read::LOOK_FIRST)
            }
            _ => false,
        });
        match i18n::in_english(|| read::look_first(app, kind)) {
            Some(why) if !knows => Err(why),
            _ => Ok(()),
        }
    }
}

/// A call as it is shown.
fn did(app: &App, call: Call) -> Did {
    let Call { id, name, input } = call;
    let tool = Called::of(app, &name).ok();
    let (input, wrong) = match input {
        Ok(input) => (input, None),
        Err(text) => (Value::Null, Some(format!("The input is no JSON object: {text}"))),
    };
    let says = tool.as_ref().filter(|_| wrong.is_none()).map(|t| t.says(app, &Input(&input)));
    Did {
        call: id,
        says: says.unwrap_or_else(|| tr!("ai-does-call", name = name)),
        kind: tool.map_or(Kind::Read, |t| t.kind()),
        tool: name,
        input,
        stage: Stage::Waits,
        returned: wrong.unwrap_or_default(),
        saved: None,
        pictures: Vec::new(),
    }
}

/// Whether the user has to allow a call first, or why it cannot be done at all.
fn asks(app: &App, did: &Did) -> Result<bool, String> {
    if did.input.is_null() {
        return Err(did.returned.clone());
    }
    let tool = Called::of(app, &did.tool)?;
    // What is wrong with it the model is told before the user is asked anything.
    i18n::in_english(|| tool.check(app, &did.input))?;
    let set = &app.settings.ai;
    // With a mistake in the file nobody knows what the user wanted.
    let rules = match store::rules(&set.folder()) {
        Ok(rules) => rules,
        Err(_) if tool.kind() == Kind::Read => return Ok(false),
        Err(_) => return Ok(true),
    };
    match rules.get(&did.tool).copied().unwrap_or_default() {
        Rule::Off => Err("The user switched this tool off.".to_owned()),
        Rule::Ask => Ok(true),
        _ if did.tool == ASK => Ok(true),
        Rule::Allow => Ok(false),
        Rule::Default => Ok(tool.always()
            || match tool.kind() {
                Kind::Read | Kind::Talk => false,
                Kind::Ui => set.ask_ui,
                Kind::Code => set.ask_code,
            }),
    }
}

/// What went wrong, as a sentence begins.
fn capital(e: &impl ToString) -> String {
    let text = e.to_string();
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}
