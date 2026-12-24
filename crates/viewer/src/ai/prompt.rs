//! What the model is told before anything is said. It stays as it is for as long as a chat goes on:
//! what changes, as what is open, comes with what the user says.

use llm::{Api, History, ToolSpec};

use super::store;
use super::tools::{self, Rule};
use crate::app::App;
use crate::post::Registry;

const PROMPT: &str = include_str!("prompt.md");

/// The history that a chat begins with.
pub fn begin(app: &App, api: Api) -> Result<History, String> {
    let folder = app.settings.ai.folder();
    store::prepare(&folder)?;
    let rules = store::rules(&folder)?;
    // One that only reads is not told that it could look.
    let blind = app.ai.model(&app.settings.ai).is_some_and(|m| m.images == Some(false));
    let on = |name: &str| rules.get(name) != Some(&Rule::Off) && !(blind && name == tools::LOOK);
    let built = tools::all().filter(|t| on(t.name)).map(tools::Tool::spec);
    let own = app.ai.own.all.iter().filter(|t| on(&t.name)).map(super::own::Own::spec);
    let tools: Vec<ToolSpec> = built.chain(own).collect();
    Ok(History::new(api, text(app), &tools))
}

/// What the model is told.
fn text(app: &App) -> String {
    let known = store::knowledge_told(&app.settings.ai.folder());
    PROMPT
        .replace("{date}", &super::today())
        .replace("{python}", &python(app))
        .replace("{knowledge}", &known)
        .trim()
        .to_owned()
}

/// What runs the scripts.
fn python(app: &App) -> String {
    let set = match app.settings.post.python.trim() {
        "" => "the one found on this computer".to_owned(),
        python => python.to_owned(),
    };
    match (&app.post.registry, app.post.python()) {
        (_, Some(is)) => {
            format!("Python {} at {}, with numpy {}", is.python, is.executable, is.numpy)
        }
        (Registry::Failed(why), None) => format!("{set}; it does not work: {}", why.text),
        _ => set,
    }
}
