//! What asks for the server of the models, the first time the chat is opened and whenever the user
//! wants to change it.

use egui::{RichText, Ui};
use llm::Api;

use super::settings::{Key, Server};
use super::Act;
use crate::app::App;
use crate::carbon::{self, Button, Hint, Severity, Size};

/// Where a key is to be kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keep {
    #[default]
    System,
    Settings,
    Variable,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Entered,
    /// The server is asked.
    Tries,
    Failed(String),
}

/// What is entered.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    /// What the user calls the server.
    pub name: String,
    pub api: Api,
    pub address: String,
    /// Empty where it stays what it is.
    pub key: String,
    pub keep: Keep,
    pub variable: String,
    /// The model, where the server does not say which it has.
    pub model: String,
    pub no_list: bool,
    /// Whether the server that is set has a key.
    has_key: bool,
    pub state: State,
}

impl Draft {
    pub fn new(was: Option<&Server>) -> Draft {
        let Some(was) = was else {
            return Draft {
                address: Api::default().usual_address().to_owned(),
                ..Draft::default()
            };
        };
        let (keep, variable) = match &was.key {
            Key::None | Key::System => (Keep::System, String::new()),
            Key::Settings(_) => (Keep::Settings, String::new()),
            Key::Variable(name) => (Keep::Variable, name.clone()),
        };
        Draft {
            name: was.name.clone(),
            api: was.api,
            address: was.address.clone(),
            keep,
            variable,
            has_key: matches!(was.key, Key::System | Key::Settings(_)),
            ..Draft::default()
        }
    }

    pub fn tries(&self) -> bool {
        self.state == State::Tries
    }

    /// Whether the key of the server that is set is meant, as it is.
    fn same_key(&self, was: Option<&Server>) -> bool {
        self.has_key
            && self.key.trim().is_empty()
            && was.is_some_and(|w| w.api == self.api && w.address.trim() == self.address.trim())
    }

    /// What was entered, but for the key.
    fn keyless(&self) -> Server {
        Server {
            name: self.name.trim().to_owned(),
            api: self.api,
            address: self.address.trim().to_owned(),
            key: Key::None,
        }
    }

    /// The server that was entered, if it is the one that is set: at most its name is another.
    pub fn named(&self, was: Option<&Server>) -> Option<Server> {
        let (server, new) = self.server(was).ok()?;
        (new.is_none() && !self.no_list && server.is(was?)).then_some(server)
    }

    /// The server that was entered, and its key where that is a new one.
    pub fn server(&self, was: Option<&Server>) -> Result<(Server, Option<String>), String> {
        let server = |key: Key| Server { key, ..self.keyless() };
        let new = self.key.trim().to_owned();
        if self.keep == Keep::Variable {
            let name = self.variable.trim();
            if name.is_empty() {
                return Err("Write the name of the environment variable that has the key.".into());
            }
            return Ok((server(Key::Variable(name.to_owned())), None));
        }
        if self.same_key(was) {
            let is = was.map(|w| w.key.clone()).unwrap_or_default();
            return match (&is, self.keep) {
                (Key::System, Keep::System) | (Key::Settings(_), Keep::Settings) => {
                    Ok((server(is), None))
                }
                // To move it, it has to be read first.
                _ => Err("Write the key again to have it kept somewhere else.".to_owned()),
            };
        }
        if new.is_empty() {
            return Ok((server(Key::None), None));
        }
        Ok(match self.keep {
            Keep::Settings => (server(Key::Settings(new.clone())), Some(new)),
            _ => (server(Key::System), Some(new)),
        })
    }
}

/// Where the widgets are, for the tests.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub name: Option<egui::Rect>,
    pub apis: Vec<egui::Rect>,
    pub address: Option<egui::Rect>,
    pub key: Option<egui::Rect>,
    pub keeps: Vec<egui::Rect>,
    pub model: Option<egui::Rect>,
    pub connect: Option<egui::Rect>,
}

fn key_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    carbon::secret_field(ui, text, "ai key", hint, egui::vec2(width, FIELD))
}

const FIELD: f32 = 32.0;

pub fn show(ui: &mut Ui, app: &mut App) -> Drawn {
    let mut drawn = Drawn::default();
    let was = app.settings.ai.server.clone();
    let ready = app.ai.link == super::Link::Ready;
    let mut draft = app.ai.setup.take().unwrap_or_else(|| Draft::new(was.as_ref()));
    let mut acts = Vec::new();
    egui::ScrollArea::vertical().id_salt("ai setup").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let width = ui.available_width() - 8.0;
        ui.set_max_width(width);
        ui.add_space(12.0);
        ui.label(RichText::new("Connect a model").font(carbon::sans(carbon::HEADING)));
        ui.label(
            "The AI Chat answers questions about your data and works the viewer for you. For that \
             it needs a server that has a language model: a service on the internet, or a program \
             on this computer, such as Strata, Ollama, LM Studio or llama.cpp.",
        );
        ui.add_space(8.0);
        ui.add_enabled_ui(!draft.tries(), |ui| {
            ui.label(carbon::key(ui, "Name (optional)"));
            let hint = draft.keyless().place();
            let size = egui::vec2(width, FIELD);
            let field = carbon::text_field(ui, &mut draft.name, "ai name", &hint, size);
            drawn.name = Some(field.rect);
            carbon::helper(ui, "What you call this connection");
            ui.add_space(8.0);
            ui.label(carbon::key(ui, "API"));
            for api in Api::ALL {
                let before = draft.api;
                let response = carbon::radio_value(ui, &mut draft.api, api, api.label());
                drawn.apis.push(response.rect);
                if draft.api != before {
                    // The usual address of the one is of no use for the other.
                    let usual = before.usual_address();
                    if draft.address.trim().is_empty() || draft.address.trim() == usual {
                        draft.address = api.usual_address().to_owned();
                    }
                    draft.no_list = false;
                }
            }
            ui.add_space(8.0);
            ui.label(carbon::key(ui, "Address"));
            let hint = draft.api.usual_address();
            let field = carbon::text_field(ui, &mut draft.address, "ai address", hint, size);
            drawn.address = Some(field.rect);
            if draft.api == Api::OpenAi {
                carbon::helper(
                    ui,
                    "On this computer mostly http://localhost and a port, as \
                                    http://localhost:11434/v1 for Ollama",
                );
            }
            ui.add_space(8.0);
            ui.label(carbon::key(ui, "API key"));
            if draft.keep == Keep::Variable {
                let hint = "ANTHROPIC_API_KEY";
                let field = carbon::text_field(ui, &mut draft.variable, "ai variable", hint, size);
                drawn.key = Some(field.rect);
                carbon::helper(ui, "The name of an environment variable that has it");
            } else {
                let hint = match draft.same_key(was.as_ref()) {
                    true => "As it is",
                    false => "None, if the server wants none",
                };
                drawn.key = Some(key_field(ui, &mut draft.key, hint, width).rect);
            }
            for (keep, name) in [
                (Keep::System, "Keep it in the keyring of the system"),
                (Keep::Settings, "Keep it in the settings of the viewer"),
                (Keep::Variable, "Read it from an environment variable"),
            ] {
                drawn.keeps.push(carbon::radio_value(ui, &mut draft.keep, keep, name).rect);
            }
            if draft.keep == Keep::Settings {
                carbon::helper(ui, "Whoever can read the settings file of the viewer can read it.");
            }
            if draft.no_list {
                ui.add_space(8.0);
                ui.label(carbon::key(ui, "Model"));
                let field = carbon::text_field(ui, &mut draft.model, "ai model", "Its name", size);
                drawn.model = Some(field.rect);
            }
        });
        ui.add_space(8.0);
        says_who(ui, &draft);
        if let State::Failed(why) = &draft.state {
            carbon::notification(ui, Severity::Error, |ui| ui.label(why));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let can = !draft.tries() && !draft.address.trim().is_empty();
            // For another name nobody has to be asked.
            let (says, hint) = match ready
                && draft.named(was.as_ref()).is_some_and(|s| Some(s) != was)
            {
                true => ("Save", "Keep the name of the connection"),
                false => ("Connect", "Ask the server which models it has, and use it from then on"),
            };
            let connect = ui.add_enabled(can, Button::primary(says));
            drawn.connect = Some(connect.rect);
            if connect.hint(hint).clicked() {
                acts.push(Act::Try);
            }
            if draft.tries() {
                ui.add(carbon::spinner(ui, 16.0));
            }
            if was.is_some() {
                if ui.add(Button::ghost("Cancel")).clicked() {
                    acts.push(Act::Setup(false));
                }
                let hint = "Take the server and its key away. Chats stay";
                if ui.add_enabled(!draft.tries(), Button::ghost("Disconnect")).hint(hint).clicked()
                {
                    acts.push(Act::Disconnect);
                }
            }
        });
        if was.is_some() {
            ui.add_space(16.0);
            others(ui, app);
        }
    });
    app.ai.setup = Some(draft);
    acts.into_iter().for_each(|act| app.ai.act(act));
    drawn
}

/// Who gets what is said, and whether others can read it.
fn says_who(ui: &mut Ui, draft: &Draft) {
    let connection = draft.keyless().connection(None);
    let host = connection.host();
    if host.is_empty() {
        return;
    }
    let what = "What you write, and what the AI looks at in your files to answer it,";
    if connection.is_here() {
        carbon::helper(
            ui,
            format!("{what} stays on this computer, as far as the server keeps it."),
        );
        return;
    }
    carbon::notification(ui, Severity::Info, |ui| ui.label(format!("{what} is sent to {host}.")));
    if connection.is_open() {
        carbon::notification(ui, Severity::Warning, |ui| {
            ui.label(
                "Not encrypted: whoever is between here and there can read all of it, the key \
                      too. Use an address with https:// if there is one.",
            )
        });
    }
}

/// What else can be set of the AI.
fn others(ui: &mut Ui, app: &mut App) {
    ui.label(RichText::new("Chats and files").font(carbon::semibold(carbon::BODY)));
    carbon::toggle(ui, &mut app.settings.ai.keep_chats, "Keep chats")
        .hint("To read them again and to go on with them. They are in the folder of the AI");
    let folder = app.settings.ai.folder();
    let open = ui.add(Button::ghost("Open the Folder of the AI").size(Size::Sm));
    let hint = format!(
        "{}\nWhat it is to know, which tools it can use, tools of your own, and the chats",
        folder.display()
    );
    if open.hint(hint).clicked() {
        let done = super::store::prepare(&folder).and_then(|()| crate::post::open_folder(&folder));
        if let Err(why) = done {
            app.notify(why, true);
        }
    }
}
