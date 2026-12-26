//! What the model is told before anything is said. It stays as it is for as long as a chat goes on:
//! what changes, as what is open, comes with what the user says.

use llm::{Api, History, ToolSpec};

use super::knowledge::Given;
use super::store;
use super::tools::{self, read, Rule};
use crate::app::App;
use crate::i18n::{self, Lang};
use crate::post::Registry;
use crate::tr;

const PROMPT: &str = include_str!("prompt.md");
/// What is said of a language that is not English.
const LANGUAGE: &str = "\n- The viewer is in {language}: its tabs, buttons and settings have \
                        {language} names for the user, and the names of buttons here are those. What \
                        the tools say of it is English; with \"user_sees_name\", that is what the user \
                        knows it by and calls it. Address the user formally, also where they do not: \
                        in German with Sie and Ihnen, never with du or dir. A script that you write has its names and \
                        descriptions in English, and in TRANSLATIONS in {language} as well.";

/// The history that a chat begins with, and what is in it of the knowledge base.
pub fn begin(app: &App, api: Api) -> Result<(History, Given), String> {
    let folder = app.settings.ai.folder();
    store::prepare(&folder)?;
    let rules = store::rules(&folder)?;
    // One that only reads is not told that it could look.
    let blind = app.ai.model(&app.settings.ai).is_some_and(|m| m.images == Some(false));
    let on = |name: &str| rules.get(name) != Some(&Rule::Off) && !(blind && name == tools::LOOK);
    let built = tools::all().filter(|t| on(t.name)).map(tools::Tool::spec);
    let own = app.ai.own.all.iter().filter(|t| on(&t.name)).map(super::own::Own::spec);
    let tools: Vec<ToolSpec> = built.chain(own).collect();
    let (known, whole) = store::knowledge_told(&folder);
    Ok((History::new(api, text(app, &known), &tools), Given::at_first(&whole)))
}

/// What the model is told. The buttons in it have the names that the user sees.
fn text(app: &App, known: &str) -> String {
    let language = i18n::current().lang;
    let speaks = match language == Lang::ENGLISH {
        true => String::new(),
        false => LANGUAGE.replace("{language}", language.is().english),
    };
    PROMPT
        .replace("{date}", &super::today())
        .replace("{language}", &speaks)
        .replace("{export}", tr!("kpi-export"))
        .replace("{export_all}", tr!("plots-export-all"))
        .replace("{save_script}", tr!("ai-save-script"))
        .replace("{undo}", tr!("ai-undo"))
        .replace("{options}", tr!("chrome-options"))
        .replace("{python}", &python(app))
        .replace("{scripts}", &i18n::in_english(|| read::scripts_in_short(app)))
        .replace("{knowledge}", known)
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
