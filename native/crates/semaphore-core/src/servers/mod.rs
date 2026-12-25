//! The servers this install knows, in `<data_dir>/servers.json`, and the names it gives their
//! notifications. Plain logic with no network, shared by every app.
//!
//! An app today has one server: the one `last-server` names, which the apps still write and start
//! from. So the list holds that one entry ([`start`], [`record_session`]):
//! - signing in on another server replaces it, with its pins;
//! - signing out keeps it, with no account;
//! - a `last-server` it doesn't name was written by a build without the list, so its entry is made
//!   from that file, as on the first start after the update.
//!
//! Nothing here fails a start or a session: a file that can't be written costs the list its next
//! change, and no more. Nothing here holds a token, and no log line holds an address.
//!
//! Fields a later build adds are kept, a later `version` is left alone, and a file that doesn't
//! read is set aside as `servers.json.corrupt` and rebuilt from `last-server`.

mod file;
mod id;
#[cfg(test)]
mod tests;

pub use id::{ServerId, scoped_tag, split_tag};

use crate::links::{ServerScheme, canonical_server_url, split_server_input};
use crate::model::SessionState;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// The list's file in the data directory.
pub const SERVERS_FILE: &str = "servers.json";
/// The file that names the server signed in to last. Not a secret: the token is in the secret store.
pub const LAST_SERVER_FILE: &str = "last-server";
/// The newest `servers.json` this build reads and writes.
const VERSION: u64 = 1;

/// The server signed in to last, if any.
pub fn read_last_server(data_dir: &Path) -> Option<String> {
    std::fs::read_to_string(data_dir.join(LAST_SERVER_FILE))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|url| !url.is_empty())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedAccount {
    pub user_id: String,
    pub username: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerEntry {
    pub id: ServerId,
    /// In `canonical_server_url`'s form.
    pub url: String,
    /// What the person typed, else the server's own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `None` until signed in, and after a sign-out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<SavedAccount>,
    /// The server of a build that had no list, whose files on this device name no server.
    #[serde(default)]
    pub legacy: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A community in the dock. Nothing pins one yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub server: ServerId,
    pub community_id: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerList {
    pub version: u64,
    #[serde(default)]
    pub servers: Vec<ServerEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<Pin>,
    /// The server last on screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<ServerId>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
    /// The file on disk isn't this build's to write.
    #[serde(skip)]
    read_only: bool,
    /// Not what the file holds: made from `last-server`.
    #[serde(skip)]
    unsaved: bool,
}

impl Default for ServerList {
    fn default() -> Self {
        Self {
            version: VERSION,
            servers: Vec::new(),
            pins: Vec::new(),
            last: None,
            extra: Map::new(),
            read_only: false,
            unsaved: false,
        }
    }
}

fn canonical(url: &str) -> Option<String> {
    canonical_server_url(&split_server_input(url, ServerScheme::Https)).ok()
}

impl ServerList {
    pub fn entry(&self, url: &str) -> Option<&ServerEntry> {
        let url = canonical(url)?;
        self.servers.iter().find(|entry| entry.url == url)
    }

    /// Makes `url`'s entry the only one, adding it if it isn't there. `false`: `url` is no server
    /// address, or no id could be made.
    fn keep_only(&mut self, url: &str, legacy: bool) -> bool {
        let Some(url) = canonical(url) else {
            return false;
        };
        let id = match self.servers.iter().find(|entry| entry.url == url) {
            Some(entry) => entry.id.clone(),
            None => {
                let Some(id) = ServerId::random() else {
                    return false;
                };
                self.servers.push(ServerEntry {
                    id: id.clone(),
                    url,
                    name: None,
                    account: None,
                    legacy,
                    extra: Map::new(),
                });
                id
            }
        };
        self.servers.retain(|entry| entry.id == id);
        self.pins.retain(|pin| pin.server == id);
        self.last = Some(id);
        true
    }

    /// A session on `url`. `name` of `None` leaves the name as it is.
    pub fn signed_in(
        &mut self,
        url: &str,
        user_id: &str,
        username: &str,
        name: Option<&str>,
    ) -> bool {
        let before = self.clone();
        if !self.keep_only(url, false) {
            return false;
        }
        if let Some(entry) = self.servers.first_mut() {
            let extra = entry
                .account
                .take()
                .filter(|account| account.user_id == user_id)
                .map(|account| account.extra)
                .unwrap_or_default();
            entry.account = Some(SavedAccount {
                user_id: user_id.to_owned(),
                username: username.to_owned(),
                extra,
            });
            if let Some(name) = name {
                entry.name = Some(name.to_owned());
            }
        }
        *self != before
    }

    /// The session on `url` ended. Another address has no entry to change.
    pub fn signed_out(&mut self, url: &str) -> bool {
        self.change(url, |entry| entry.account = None)
    }

    /// The name of `url`'s entry, or none.
    pub fn set_name(&mut self, url: &str, name: Option<&str>) -> bool {
        self.change(url, |entry| entry.name = name.map(str::to_owned))
    }

    fn change(&mut self, url: &str, change: impl FnOnce(&mut ServerEntry)) -> bool {
        let Some(url) = canonical(url) else {
            return false;
        };
        let Some(entry) = self.servers.iter_mut().find(|entry| entry.url == url) else {
            return false;
        };
        let before = entry.clone();
        change(entry);
        *entry != before
    }
}

/// One load-change-save at a time in this process.
static WRITING: Mutex<()> = Mutex::new(());

/// Loads, applies `change`, and saves if that or the load made something new.
fn update(data_dir: &Path, change: impl FnOnce(&mut ServerList, Option<&str>) -> bool) {
    // No data directory: nothing is kept (and nothing lands in the working directory).
    if data_dir.as_os_str().is_empty() {
        return;
    }
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let last_server = read_last_server(data_dir);
    let mut list = ServerList::load(data_dir, last_server.as_deref());
    let changed = change(&mut list, last_server.as_deref());
    if (changed || list.unsaved)
        && !list.read_only
        && let Err(error) = list.save(data_dir)
    {
        log::warn!("cannot save the server list: {error}");
    }
}

/// At each start, before anything signs in: the list comes to name the server `last-server`
/// does. `name` gives what this device calls an address, if it calls it anything.
pub fn start(data_dir: &Path, name: impl FnOnce(&str) -> Option<String>) {
    update(data_dir, |list, last_server| {
        let Some(url) = last_server else {
            return false;
        };
        let mut changed = list.entry(url).is_none() && list.keep_only(url, true);
        if let Some(name) = name(url) {
            changed |= list.set_name(url, Some(&name));
        }
        changed
    });
}

/// Writes what `core`'s session on `url` says now: signed in, or signed out for good (a restore
/// that couldn't reach the server keeps its session, and changes nothing). The session is read
/// inside the write lock, so of two calls the later one has the last word. `name` is what the
/// person typed for this server; without one the server's own is used.
pub fn record_session(data_dir: &Path, core: &crate::Core, url: &str, name: Option<&str>) {
    update(data_dir, |list, _| match core.session() {
        SessionState::SignedIn { me } => {
            let own = core
                .server_info()
                .filter(|info| canonical(&info.url) == canonical(url))
                .and_then(|info| info.name);
            list.signed_in(url, &me.id, &me.username, name.or(own.as_deref()))
        }
        SessionState::SignedOut => {
            let ended = core.last_sign_out().is_some()
                || core
                    .services()
                    .is_some_and(|services| !services.backend.has_stored_session());
            ended && list.signed_out(url)
        }
        SessionState::SigningIn | SessionState::SignInFailed { .. } => false,
    });
}

/// `url`'s session was ended by the app itself, which is about to point `core` elsewhere.
pub fn record_sign_out(data_dir: &Path, url: &str) {
    update(data_dir, |list, _| list.signed_out(url));
}

/// Renames `url`'s entry, or takes its name away.
pub fn rename(data_dir: &Path, url: &str, name: Option<&str>) {
    update(data_dir, |list, _| list.set_name(url, name));
}
