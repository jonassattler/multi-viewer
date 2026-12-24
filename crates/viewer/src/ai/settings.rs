//! What is set of the AI: where the models are, what the AI may do unasked, and the folder of its
//! files.

use std::path::PathBuf;

use llm::{Api, Connection};
use serde::{Deserialize, Serialize};

/// Where the key of a server is.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Key {
    /// It wants none, as one on this computer.
    #[default]
    None,
    /// In what the system has for passwords.
    System,
    /// In the settings, where whoever can read those can read it.
    Settings(String),
    /// In an environment variable of this name.
    Variable(String),
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Key::None => f.write_str("None"),
            Key::System => f.write_str("System"),
            // It is never written anywhere by mistake.
            Key::Settings(_) => f.write_str("Settings(…)"),
            Key::Variable(name) => f.debug_tuple("Variable").field(name).finish(),
        }
    }
}

/// Where a server is that is on none other.
pub const HERE: &str = "this computer";

/// Who has the models.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    /// What the user calls it; empty if they gave it no name.
    pub name: String,
    pub api: Api,
    pub address: String,
    pub key: Key,
}

impl Server {
    pub fn connection(&self, key: Option<String>) -> Connection {
        Connection { api: self.api, address: self.address.trim().to_owned(), key }
    }

    /// Whether it is the same one, whatever it is called.
    pub fn is(&self, other: &Server) -> bool {
        (self.api, &self.address, &self.key) == (other.api, &other.address, &other.key)
    }

    /// What it is called: its name, or else where it is.
    pub fn called(&self) -> String {
        match self.name.trim() {
            "" => self.place(),
            name => name.to_owned(),
        }
    }

    /// Where it is.
    pub fn place(&self) -> String {
        let connection = self.connection(None);
        if connection.is_here() {
            HERE.to_owned()
        } else {
            connection.host()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    /// Where its files are; empty for the platform's usual place.
    pub folder: String,
    /// None until the user said it.
    pub server: Option<Server>,
    /// The id of the model that was chosen last.
    pub model: String,
    /// Whether it has to ask before it runs code, and before it changes what is seen.
    pub ask_code: bool,
    pub ask_ui: bool,
    /// Whether chats are kept, to read them again and to go on with them.
    pub keep_chats: bool,
}

impl Default for AiSettings {
    fn default() -> AiSettings {
        AiSettings {
            folder: String::new(),
            server: None,
            model: String::new(),
            ask_code: true,
            ask_ui: false,
            keep_chats: true,
        }
    }
}

impl AiSettings {
    /// The folder of its files: its tools, what it is to know, its chats and drafts.
    pub fn folder(&self) -> PathBuf {
        match self.folder.trim() {
            "" => default_folder(),
            folder => std::path::absolute(folder).unwrap_or_else(|_| folder.into()),
        }
    }

    /// The environment variable that the key is in, if it is in one.
    pub fn key_variable(&self) -> Option<String> {
        match &self.server.as_ref()?.key {
            Key::Variable(name) => Some(name.clone()),
            _ => None,
        }
    }

    /// The scripts it wrote that nobody saved yet, in folders like those of the others.
    pub fn drafts(&self) -> PathBuf {
        self.folder().join("drafts")
    }
}

/// Beside the scripts, where the platform has a program's data.
pub fn default_folder() -> PathBuf {
    crate::files::data_folder(false).join("llm")
}
