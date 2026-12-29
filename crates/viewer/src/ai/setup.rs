//! What asks for the server of the models, the first time the chat is opened and whenever the user
//! wants to change it.

use egui::{RichText, Ui};
use llm::Api;

use super::settings::{Key, Server};
use super::Act;
use crate::app::App;
use crate::carbon::{self, Button, Hint, Severity, Size};
use crate::tr;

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
                return Err(tr!("ai-key-variable-none").into());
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
                _ => Err(tr!("ai-key-again").to_owned()),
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
        let width = (ui.available_width() - 8.0).max(0.0);
        ui.set_max_width(width);
        ui.add_space(12.0);
        ui.label(RichText::new(tr!("ai-connect-title")).font(carbon::sans(carbon::HEADING)));
        ui.label(tr!("ai-connect-about"));
        ui.add_space(8.0);
        ui.add_enabled_ui(!draft.tries(), |ui| {
            ui.label(carbon::key(ui, tr!("ai-set-name")));
            let hint = draft.keyless().place();
            let size = egui::vec2(width, FIELD);
            let field = carbon::text_field(ui, &mut draft.name, "ai name", &hint, size);
            drawn.name = Some(field.rect);
            carbon::helper(ui, tr!("ai-set-name-about"));
            ui.add_space(8.0);
            ui.label(carbon::key(ui, "API"));
            for api in Api::ALL {
                let before = draft.api;
                let response = carbon::radio_value(ui, &mut draft.api, api, called(api));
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
            ui.label(carbon::key(ui, tr!("ai-set-address")));
            let hint = draft.api.usual_address();
            let field = carbon::text_field(ui, &mut draft.address, "ai address", hint, size);
            drawn.address = Some(field.rect);
            if draft.api == Api::OpenAi {
                carbon::helper(ui, tr!("ai-set-address-about"));
            }
            ui.add_space(8.0);
            ui.label(carbon::key(ui, tr!("ai-set-key")));
            if draft.keep == Keep::Variable {
                let hint = "ANTHROPIC_API_KEY";
                let field = carbon::text_field(ui, &mut draft.variable, "ai variable", hint, size);
                drawn.key = Some(field.rect);
                carbon::helper(ui, tr!("ai-set-key-variable"));
            } else {
                let hint = match draft.same_key(was.as_ref()) {
                    true => tr!("ai-set-key-same"),
                    false => tr!("ai-set-key-none"),
                };
                drawn.key = Some(key_field(ui, &mut draft.key, hint, width).rect);
            }
            for (keep, name) in [
                (Keep::System, tr!("ai-keep-system")),
                (Keep::Settings, tr!("ai-keep-settings")),
                (Keep::Variable, tr!("ai-keep-variable")),
            ] {
                drawn.keeps.push(carbon::radio_value(ui, &mut draft.keep, keep, name).rect);
            }
            if draft.keep == Keep::Settings {
                carbon::helper(ui, tr!("ai-keep-settings-about"));
            }
            if draft.no_list {
                ui.add_space(8.0);
                ui.label(carbon::key(ui, tr!("ai-model")));
                let field =
                    carbon::text_field(ui, &mut draft.model, "ai model", tr!("ai-set-model"), size);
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
            let (says, hint) =
                match ready && draft.named(was.as_ref()).is_some_and(|s| Some(s) != was) {
                    true => (tr!("export-save"), tr!("ai-save.hint")),
                    false => (tr!("ai-connect"), tr!("ai-connect.hint")),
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
                if ui.add(Button::ghost(tr!("common-cancel"))).clicked() {
                    acts.push(Act::Setup(false));
                }
                let hint = tr!("ai-disconnect.hint");
                if ui
                    .add_enabled(!draft.tries(), Button::ghost(tr!("ai-disconnect")))
                    .hint(hint)
                    .clicked()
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
    if connection.is_here() {
        carbon::helper(ui, tr!("ai-data-here"));
        return;
    }
    carbon::notification(ui, Severity::Info, |ui| ui.label(tr!("ai-data-goes", host = host)));
    if connection.is_open() {
        carbon::notification(ui, Severity::Warning, |ui| ui.label(tr!("ai-open-connection")));
    }
}

/// What else can be set of the AI.
fn others(ui: &mut Ui, app: &mut App) {
    ui.label(RichText::new(tr!("ai-files-title")).font(carbon::semibold(carbon::BODY)));
    carbon::toggle(ui, &mut app.settings.ai.keep_chats, tr!("ai-keep-chats"))
        .hint(tr!("ai-keep-chats.hint"));
    let folder = app.settings.ai.folder();
    let open = ui.add(Button::ghost(tr!("ai-open-folder")).size(Size::Sm));
    let hint = tr!("ai-open-folder.hint", folder = folder.display());
    if open.hint(hint).clicked() {
        let done = super::store::prepare(&folder).and_then(|()| crate::post::open_folder(&folder));
        if let Err(why) = done {
            app.notify(why, true);
        }
    }
}
/// What an API is called.
fn called(api: Api) -> &'static str {
    match api {
        Api::OpenAi => tr!("ai-api-openai"),
        Api::Anthropic => api.label(),
    }
}
