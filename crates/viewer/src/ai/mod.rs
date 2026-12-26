//! The AI in the viewer: a chat beside the plots, with a model that answers questions about the
//! data and works the viewer with the tools it has.
//!
//! - [`settings`]: where the models are and what the AI may do unasked, [`key`]: its key;
//! - [`setup`]: what asks for that, [`pane`]: the chat, [`markdown`]: what the model says in it;
//! - [`chat`]: what goes on in one, [`prompt`]: what the model is told first;
//! - [`tools`]: what it can do;
//! - [`store`]: the folder of its files: what it is to know, chats, drafts of scripts;
//! - [`knowledge`]: what of that is about what is open;
//! - [`title`]: what a chat is called;
//! - [`label`]: what an AI had a part in, and how that is said.
//!
//! What the panel asks for is an [`Act`], done at the start of the next frame, as the actions of the
//! rest of the viewer are at the end of one.

pub mod chat;
pub mod key;
mod knowledge;
pub mod label;
pub mod markdown;
pub mod own;
pub mod pane;
mod prompt;
pub mod run;
pub mod settings;
pub mod setup;
pub mod store;
pub mod title;
pub mod tools;
pub mod undo;

use std::collections::HashMap;

use llm::{Api, Error, Limits, Model, Provider};

pub use settings::AiSettings;

use crate::app::App;
use crate::post::MadeOf;
use crate::tr;
use chat::{Chat, Decision, ASK};
use settings::{Key, Server};
use store::{By, Head, Kept};

/// The day it is, as it is written in what the AI makes: `2026-12-23`, by UTC.
pub fn today() -> String {
    let now = tsmodel::meta::format_utc_ns(now().saturating_mul(1_000_000_000) as i64);
    now.chars().take(10).collect()
}

/// Seconds since 1970.
pub(crate) fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

/// What a job for the AI came to.
pub enum Done {
    /// The server that is set was asked for its models.
    Linked { stamp: u64, result: Linked },
    /// So was one that is not set yet.
    Tried { stamp: u64, server: Server, result: Linked },
    /// The chats that are kept.
    Chats(Vec<Head>),
    /// One of them was read.
    Opened(Result<Box<(Head, Kept)>, String>),
    /// The user's own tools were read.
    Own { stamp: u64, read: Result<Vec<own::Told>, String> },
    /// Something with the files of the chats failed.
    Failed(String),
}

/// A connection with the models it has, or why there is none. One that does not say which models it
/// has is one all the same.
type Linked = Result<(Provider, Result<Vec<Model>, String>), String>;

/// Whether there is a connection.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Link {
    /// Nobody tried yet.
    #[default]
    Unset,
    Connecting,
    Ready,
    Failed(String),
}

/// What the panel asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Say what is written.
    Say,
    Stop,
    Decide(Decision),
    /// One of several options, or no longer that one.
    PickOption(String),
    GoOn,
    /// Take back what was changed after an entry of the chat, or have it again; the user is asked
    /// first where more would go with it, unless they are sure.
    Undo(usize, bool),
    /// Leave it as it is.
    KeepChanges,
    /// Ask where the draft that an entry of the chat wrote is to be saved, or no longer.
    SaveAs(Option<usize>),
    /// Save it as was entered.
    Save,
    New,
    /// List the chats, or no longer.
    List(bool),
    Open(String),
    /// Call one something else.
    Rename(String, String),
    Delete(String),
    /// Ask for the models again.
    Connect,
    /// Try what was entered for a server.
    Try,
    /// Take the server and its key away.
    Disconnect,
    Pick(String),
    Setup(bool),
}

/// What is entered to save a draft among the scripts.
#[derive(Clone, Debug, PartialEq)]
pub struct Saving {
    /// The entry of the chat that wrote it, and its key.
    pub entry: usize,
    pub draft: String,
    pub name: String,
    /// The folder in that of its kind, or none.
    pub folder: String,
    pub wrong: Option<String>,
}

/// A chat of the list that is given another name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Renaming {
    pub id: String,
    /// What is written, and whether that is what it was called: the user is to write next then.
    pub title: String,
    pub fresh: bool,
}

#[derive(Default)]
pub struct Ai {
    pub link: Link,
    provider: Option<Provider>,
    /// Those the server has.
    pub models: Vec<Model>,
    pub chat: Option<Chat>,
    /// What is entered for the connection, while that is.
    pub setup: Option<setup::Draft>,
    /// The chats there are, while they are listed.
    pub chats: Option<Vec<Head>>,
    /// What is written and not said yet.
    pub input: String,
    /// What the user points at with it.
    pub about: Vec<MadeOf>,
    /// Whether the user is to write next.
    pub(crate) focus: bool,
    /// The options picked of a question that takes several.
    pub picked: Vec<String>,
    /// The draft that the user is about to save.
    pub saving: Option<Saving>,
    pub limits: Limits,
    /// The user's own tools.
    pub own: own::Owned,
    /// The id of the chat that the tool which runs is called in.
    pub(crate) current: String,
    /// The drafts that were saved, and what each is now: the model may still call them drafts.
    pub(crate) saved: HashMap<String, String>,
    tidied: bool,
    acts: Vec<Act>,
    stamp: u64,
    /// The chat of the list that is asked about before it is deleted.
    pub(crate) deleting: Option<String>,
    pub(crate) renaming: Option<Renaming>,
    /// The chats that the user left while the model was asked what they could be called.
    left: Vec<Chat>,
    /// How tall the entries of the chat are, and of what that is so.
    pub(crate) heights: Vec<(f32, u64)>,
    /// Where the panel drew its widgets last frame, for the tests.
    pub last: pane::Drawn,
}

impl Ai {
    pub fn act(&mut self, act: Act) {
        self.acts.push(act);
    }

    /// Whether the chat does something, and whether that waits for the user.
    pub fn at_work(&self) -> Option<bool> {
        let chat = self.chat.as_ref()?;
        chat.at_work().then(|| chat.asking().is_some())
    }

    /// Whether anything is still to come: a reply, a tool, or a connection.
    pub fn busy(&self) -> bool {
        let named = self.chat.iter().chain(&self.left).any(Chat::seeks_name);
        let asks = named || self.at_work() == Some(false) || self.link == Link::Connecting;
        asks || !self.acts.is_empty() || self.setup.as_ref().is_some_and(|s| s.tries())
    }

    /// What answers: the connection and the model that is chosen.
    pub fn provider(&self, set: &AiSettings) -> Option<(Provider, Model)> {
        Some((self.provider.clone()?, self.model(set)?))
    }

    /// The model that is chosen, or the one that is meant where none is.
    pub fn model(&self, set: &AiSettings) -> Option<Model> {
        let there = |id: &str| self.models.iter().find(|m| m.id == id).cloned();
        if !set.model.is_empty() {
            return Some(there(&set.model).unwrap_or_else(|| Model::called(&set.model)));
        }
        match self.models.as_slice() {
            [one] => Some(one.clone()),
            _ if set.server.as_ref().is_some_and(|s| s.api == Api::Anthropic) => there(USUAL),
            _ => None,
        }
    }

    /// Another server is set: nothing of the last one is left.
    pub(crate) fn disconnect(&mut self) {
        self.stamp += 1;
        self.setup = None;
        self.link = Link::Unset;
        self.provider = None;
        self.models.clear();
    }
}

/// Of Anthropic's models, unless another one is chosen.
const USUAL: &str = "claude-opus-5-6";

/// Ask a server for its models. This may wait for the user to unlock the keyring.
fn link(server: &Server, key: Result<Option<String>, String>) -> Linked {
    let provider = Provider::new(server.connection(key?));
    match provider.models() {
        Ok(models) => Ok((provider, Ok(models))),
        // It is there, and has no list of them.
        Err(Error::Refused { status: 404 | 405 | 501, .. }) => {
            Ok((provider, Err(tr!("ai-no-list").to_owned())))
        }
        Err(e) => Err(sentence(&e.to_string())),
    }
}

/// With a capital at its beginning and a full stop at its end.
fn sentence(text: &str) -> String {
    let mut chars = text.trim().chars();
    let text: String = chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect();
    if text.ends_with(['.', '!', '?']) {
        text
    } else {
        format!("{text}.")
    }
}

impl App {
    /// Have the chat open, to say something about this.
    pub(crate) fn ask_ai(&mut self, about: Vec<MadeOf>) {
        self.settings.chat_open = true;
        self.ai.chats = None;
        self.ai.focus = true;
        for of in about {
            if !self.ai.about.contains(&of) {
                self.ai.about.push(of);
            }
        }
    }

    /// What the user points at that is still there: what each is called, and its id.
    pub(crate) fn pointed_at(&self) -> Vec<(MadeOf, String, String)> {
        let there = |of: &MadeOf| {
            let id = tools::id_of(*of);
            let is = tools::source_of(self, &id).is_ok();
            is.then(|| (*of, self.source_name(*of).without_ai().text().to_owned(), id))
        };
        self.ai.about.iter().filter_map(there).collect()
    }

    /// Do what the panel asked for, and go on with what the chat is at.
    pub(crate) fn ai_work(&mut self, ctx: &egui::Context) {
        for act in std::mem::take(&mut self.ai.acts) {
            self.ai_apply(act, ctx);
        }
        for mut chat in std::mem::take(&mut self.ai.left) {
            chat.work(self);
            match chat.seeks_name() {
                true => self.ai.left.push(chat),
                false if chat.head.provisional => {}
                false => self.ai_call(&chat.head.id, &chat.head.title, By::Model),
            }
        }
        let Some(mut chat) = self.ai.chat.take() else { return };
        if chat.work(self) {
            ctx.request_repaint();
        }
        if chat.at_work() {
            // A tool that is not done may be at any time.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if chat.to_keep() {
            chat.head.changed = now();
            self.ai_keep(&chat);
        }
        self.ai.chat = Some(chat);
    }

    /// Call a chat something else, wherever its name is: in the chat, in the list and in its file.
    fn ai_call(&mut self, id: &str, title: &str, by: By) {
        let open = self.ai.chat.iter_mut().map(|chat| &mut chat.head);
        for head in open.chain(self.ai.chats.iter_mut().flatten()).filter(|head| head.id == id) {
            head.call(title, by);
        }
        let called = store::call(&self.settings.ai.folder(), id, title, by);
        if let (Err(why), By::User) = (called, by) {
            self.notify(tr!("ai-chat-not-renamed", why = why), true);
        }
    }

    /// The viewer is closed: what goes on is stopped, and kept as far as it came. No job would be
    /// waited for any more.
    pub fn ai_exit(&mut self) {
        let Some(mut chat) = self.ai.chat.take() else { return };
        if chat.at_work() {
            chat.stop(self);
            chat.work(self);
        }
        if self.settings.ai.keep_chats && !chat.entries.is_empty() {
            let folder = self.settings.ai.folder();
            store::keep(&folder, chat.head.clone(), chat.kept());
            let _ = store::write(&folder, &chat.head.id);
        }
        self.ai.chat = Some(chat);
    }

    fn ai_keep(&self, chat: &Chat) {
        if !self.settings.ai.keep_chats {
            return;
        }
        let (folder, id) = (self.settings.ai.folder(), chat.head.id.clone());
        store::keep(&folder, chat.head.clone(), chat.kept());
        self.jobs.spawn_quietly(move |send| {
            if let Err(why) = store::write(&folder, &id) {
                send(crate::files::Msg::Ai(Done::Failed(tr!("ai-chat-not-kept", why = why))));
            }
        });
    }

    /// Ask the server for its models, if there is one.
    pub(crate) fn ai_connect(&mut self) {
        let Some(server) = self.settings.ai.server.clone() else { return };
        self.ai.disconnect();
        self.ai.link = Link::Connecting;
        let stamp = self.ai.stamp;
        // What the model is told of them has to be known when a chat begins.
        self.want_scripts();
        self.want_own();
        if !std::mem::replace(&mut self.ai.tidied, true) {
            let folder = self.settings.ai.folder();
            self.jobs.spawn_quietly(move |_| store::tidy(&folder));
        }
        self.jobs.spawn_quietly(move |send| {
            let result = link(&server, key::read(&server));
            send(crate::files::Msg::Ai(Done::Linked { stamp, result }));
        });
    }

    fn ai_apply(&mut self, act: Act, ctx: &egui::Context) {
        match act {
            Act::Say => self.ai_say(ctx),
            Act::Undo(at, sure) => {
                let Some(mut chat) = self.ai.chat.take() else { return };
                chat.undo(self, at, sure);
                self.ai.chat = Some(chat);
            }
            Act::SaveAs(None) => self.ai.saving = None,
            Act::SaveAs(Some(entry)) => {
                let draft = self.ai.chat.as_ref().and_then(|chat| chat.unsaved(entry));
                self.ai.saving = draft.map(|draft| {
                    let name = draft.rsplit('/').next().unwrap_or_default().to_owned();
                    Saving { entry, draft, name, folder: String::new(), wrong: None }
                });
            }
            Act::Save => {
                let Some(mut saving) = self.ai.saving.take() else { return };
                match self.save_draft(&saving.draft, &saving.folder, &saving.name) {
                    Ok(key) => {
                        if let Some(chat) = &mut self.ai.chat {
                            chat.was_saved(saving.entry, saving.draft, key);
                        }
                    }
                    Err(why) => {
                        saving.wrong = Some(why);
                        self.ai.saving = Some(saving);
                    }
                }
            }
            Act::KeepChanges => {
                if let Some(chat) = &mut self.ai.chat {
                    chat.undoes = None;
                }
            }
            Act::Stop | Act::Decide(_) | Act::GoOn => {
                let Some(mut chat) = self.ai.chat.take() else { return };
                match act {
                    Act::Stop => chat.stop(self),
                    Act::Decide(decision) => chat.decide(self, decision),
                    _ => chat.go_on(self),
                }
                self.ai.picked.clear();
                self.ai.chat = Some(chat);
            }
            Act::PickOption(option) => {
                match self.ai.picked.iter().position(|picked| *picked == option) {
                    Some(i) => _ = self.ai.picked.remove(i),
                    None => self.ai.picked.push(option),
                }
            }
            Act::New => self.ai_leave(None),
            Act::List(false) => {
                self.ai.chats = None;
                self.ai.renaming = None;
            }
            Act::List(true) => {
                self.ai.chats = Some(Vec::new());
                self.ai_list();
            }
            Act::Open(id) => {
                let folder = self.settings.ai.folder();
                self.jobs.spawn_quietly(move |send| {
                    let read = store::load(&folder, &id).map(Box::new);
                    send(crate::files::Msg::Ai(Done::Opened(read)));
                });
            }
            Act::Rename(id, title) => self.ai_call(&id, &title, By::User),
            Act::Delete(id) => {
                if self.ai.chat.as_ref().is_some_and(|c| c.head.id == id) {
                    // It would be written again otherwise.
                    self.ai_leave(None);
                }
                if let Err(why) = store::delete(&self.settings.ai.folder(), &id) {
                    self.notify(tr!("ai-chat-not-deleted", why = why), true);
                }
                self.ai.deleting = None;
                self.read_scripts();
                self.ai_list();
            }
            Act::Connect => self.ai_connect(),
            Act::Try => self.ai_try(),
            Act::Disconnect => {
                if let Some(server) = self.settings.ai.server.take() {
                    if server.key == Key::System {
                        self.jobs.spawn_quietly(move |_| key::forget(&server));
                    }
                }
                self.settings.ai.model.clear();
                self.ai.disconnect();
                self.ai.setup = None;
            }
            Act::Pick(model) => {
                self.settings.ai.model = model;
                let answers = self.ai.provider(&self.settings.ai);
                if let (Some(chat), Some((provider, model))) = (&mut self.ai.chat, answers) {
                    chat.change(provider, model);
                }
            }
            Act::Setup(open) => {
                self.ai.setup = open.then(|| setup::Draft::new(self.settings.ai.server.as_ref()));
            }
        }
    }

    /// Another chat in the place of the one there is, or a new one.
    fn ai_leave(&mut self, to: Option<Chat>) {
        if let Some(mut chat) = self.ai.chat.take() {
            if chat.at_work() {
                chat.stop(self);
                chat.work(self);
            }
            if chat.to_keep() {
                chat.head.changed = now();
                self.ai_keep(&chat);
            }
            if chat.seeks_name() {
                self.ai.left.push(chat);
            }
        }
        self.ai.heights.clear();
        self.ai.picked.clear();
        self.ai.saving = None;
        self.ai.saved.extend(to.iter().flat_map(Chat::all_saved));
        self.ai.chat = to;
    }

    fn ai_list(&self) {
        let folder = self.settings.ai.folder();
        self.jobs.spawn_quietly(move |send| {
            send(crate::files::Msg::Ai(Done::Chats(store::chats(&folder))));
        });
    }

    /// What is written is said: to the model, or to the tool that asks.
    fn ai_say(&mut self, ctx: &egui::Context) {
        let text = self.ai.input.trim().to_owned();
        if text.is_empty() {
            return;
        }
        // A chat has the tools that there were when it began.
        let begins = self.ai.chat.as_ref().is_none_or(|chat| chat.history().is_none());
        if begins && !self.want_own() {
            return self.ai.act(Act::Say);
        }
        let chat = self.ai.chat.take();
        let mut chat = chat.unwrap_or_else(|| Chat::new(store::new_id(&self.settings.ai.folder())));
        let (names, ids): (Vec<_>, Vec<_>) =
            self.pointed_at().into_iter().map(|(_, name, id)| (name, id)).unzip();
        match chat.asking().map(|did| did.tool == ASK) {
            Some(true) if ids.is_empty() => chat.decide(self, Decision::Answer(text)),
            Some(true) => {
                let text = format!("{text}\n[The user points at: {}]", ids.join(", "));
                chat.decide(self, Decision::Answer(text));
            }
            Some(false) => chat.decide(self, Decision::Deny(text)),
            // It is not lost, and can be said once the model is done.
            None if chat.at_work() => {
                self.ai.chat = Some(chat);
                return;
            }
            None => {
                let ctx = ctx.clone();
                chat.say(self, &text, names, &ids, move || ctx.request_repaint());
            }
        }
        self.ai.input.clear();
        self.ai.about.clear();
        self.ai.picked.clear();
        self.ai.chat = Some(chat);
    }

    /// See whether what was entered for a server is one, and use it from then on.
    fn ai_try(&mut self) {
        let Some(draft) = &mut self.ai.setup else { return };
        let was = self.settings.ai.server.as_ref();
        if let Some(server) = draft.named(was).filter(|s| Some(s) != was) {
            if self.ai.link == Link::Ready {
                self.settings.ai.server = Some(server);
                self.ai.setup = None;
                return;
            }
        }
        let (server, key) = match draft.server(self.settings.ai.server.as_ref()) {
            Ok(entered) => entered,
            Err(why) => return draft.state = setup::State::Failed(why),
        };
        draft.state = setup::State::Tries;
        self.ai.stamp += 1;
        let stamp = self.ai.stamp;
        self.jobs.spawn_quietly(move |send| {
            // One that is not typed anew is where it was.
            let is = key.clone().map_or_else(|| key::read(&server), |key| Ok(Some(key)));
            let result = link(&server, is).and_then(|linked| {
                if let (Key::System, Some(key)) = (&server.key, &key) {
                    key::keep(&server, key)?;
                }
                Ok(linked)
            });
            send(crate::files::Msg::Ai(Done::Tried { stamp, server, result }));
        });
    }

    pub(crate) fn ai_done(&mut self, done: Done) {
        match done {
            Done::Linked { stamp, result } if stamp == self.ai.stamp => match result {
                Ok(linked) => self.ai_linked(linked),
                Err(why) => self.ai.link = Link::Failed(why),
            },
            Done::Tried { stamp, server, result } if stamp == self.ai.stamp => {
                let Some(draft) = &mut self.ai.setup else { return };
                match result {
                    Err(why) => draft.state = setup::State::Failed(why),
                    Ok((_, Err(why))) if draft.model.trim().is_empty() => {
                        draft.no_list = true;
                        draft.state = setup::State::Failed(tr!("ai-name-it", why = why));
                    }
                    Ok(linked) => {
                        let mut model = draft.model.trim().to_owned();
                        let was = &self.settings.ai;
                        if model.is_empty() && was.server.as_ref().is_some_and(|w| w.is(&server)) {
                            model.clone_from(&was.model);
                        }
                        self.settings.ai.server = Some(server);
                        self.settings.ai.model = model;
                        self.ai.setup = None;
                        self.ai_linked(linked);
                        self.want_scripts();
                    }
                }
            }
            Done::Linked { .. } | Done::Tried { .. } => {}
            Done::Chats(all) => {
                if let Some(chats) = &mut self.ai.chats {
                    *chats = all;
                }
            }
            Done::Opened(Ok(read)) => {
                let (head, kept) = *read;
                self.ai.chats = None;
                self.ai_leave(Some(Chat::opened(head, kept)));
            }
            Done::Own { stamp, read } => {
                for wrong in self.ai.own.read(stamp, read) {
                    self.notify(wrong, true);
                }
            }
            Done::Opened(Err(why)) => self.notify(tr!("ai-chat-unread", why = why), true),
            Done::Failed(why) => self.notify(why, true),
        }
    }

    fn ai_linked(&mut self, (provider, models): (Provider, Result<Vec<Model>, String>)) {
        self.ai.provider = Some(provider);
        self.ai.models = models.unwrap_or_default();
        self.ai.link = Link::Ready;
        let set = &mut self.settings.ai;
        // One that the server no longer has cannot be meant.
        let there =
            |id: &str| self.ai.models.is_empty() || self.ai.models.iter().any(|m| m.id == id);
        if !set.model.is_empty() && !there(&set.model) {
            set.model.clear();
        }
    }
}
