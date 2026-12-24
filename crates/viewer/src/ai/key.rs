//! The key of the server of the models: in the keyring of the system, in the settings, or in the
//! environment. All of this may wait for the user to unlock something, so none of it is done on the
//! thread of the UI.

use llm::Connection;

use super::settings::{Key, Server};

/// Under what the key of a server is kept: another server has one of its own.
fn entry(server: &Server) -> Result<keyring::Entry, String> {
    let of = Connection { api: server.api, address: server.address.clone(), key: None };
    keyring::Entry::new("multi-viewer", &of.host()).map_err(|e| why(&e))
}

fn why(e: &keyring::Error) -> String {
    match e {
        keyring::Error::NoDefaultStore => {
            let status = keyring::Entry::store_status().as_ref().err().map(ToString::to_string);
            status.unwrap_or_else(|| "the system has no keyring".to_owned())
        }
        e => e.to_string(),
    }
}

/// The key of a server, or that it is not to be had.
pub fn read(server: &Server) -> Result<Option<String>, String> {
    match &server.key {
        Key::None => Ok(None),
        Key::Settings(key) => Ok(Some(key.trim().to_owned())),
        Key::Variable(name) => match std::env::var(name.trim()) {
            Ok(key) if !key.trim().is_empty() => Ok(Some(key.trim().to_owned())),
            _ => Err(format!("The environment variable {} is not set", name.trim())),
        },
        Key::System => match entry(server)?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => {
                Err(format!("The keyring of the system has no key for {}", host(server)))
            }
            Err(e) => Err(format!("The keyring of the system cannot be read: {}", why(&e))),
        },
    }
}

/// Keep the key of a server in the keyring of the system.
pub fn keep(server: &Server, key: &str) -> Result<(), String> {
    let kept = entry(server).and_then(|entry| entry.set_password(key).map_err(|e| why(&e)));
    kept.map_err(|why| format!("The keyring of the system cannot keep the key: {why}"))
}

/// Take it out of there again. That it was not there is as good.
pub fn forget(server: &Server) {
    if let Ok(entry) = entry(server) {
        let _ = entry.delete_credential();
    }
}

fn host(server: &Server) -> String {
    server.connection(None).host()
}
