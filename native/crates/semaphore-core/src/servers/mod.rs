//! The servers this install knows, in `<data_dir>/servers.json`, and the names it gives their
//! notifications. Plain logic with no network, shared by every app.
//!
//! An app today has one server: the one `last-server` names, which the apps still write and start
//! from. In the list it is the entry `last` names, and the only one this build changes ([`start`],
//! [`record_session`]). Any other entry, and its pins, is left as it is:
//! - signing in on a server the list doesn't have replaces that entry, with its pins (another
//!   account on the same address is added beside it instead);
//! - signing in on one it does have makes that one `last`;
//! - signing out keeps the entry, with no account;
//! - a `last-server` no entry has was written by a build without the list, so its entry is made
//!   from that file, as on the first start after the update.
//!
//! Nothing here fails a start or a session: a file that can't be written costs the list its next
//! change, and no more. Nothing here holds a token, and no log line holds an address.
//!
//! Fields a later build adds are kept, a later `version` is left alone, and a file that doesn't
//! read is set aside as `servers.json.corrupt` and rebuilt from `last-server`.

mod account;
mod call_slot;
mod file;
mod id;
pub mod merge;
mod route;
#[cfg(test)]
mod tests;

pub use account::{account_key, person_key, person_of};
pub use call_slot::{CallHandle, CallSlot};
pub use id::{ServerId, scoped_tag, split_tag};
pub use route::{LinkRoute, LinkSource, route_link};

use crate::links::{ServerScheme, canonical_server_url, split_server_input};
use crate::model::SessionState;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The list's file in the data directory.
pub const SERVERS_FILE: &str = "servers.json";
/// The file that names the server signed in to last. Not a secret: the token is in the secret store.
pub const LAST_SERVER_FILE: &str = "last-server";
/// The newest `servers.json` this build reads and writes. A later build needs version 2 for a
/// change this build would get wrong, because it leaves such a file alone:
/// - a field it reads (`servers`, `id`, `url`, `name`, `account.user_id`, `account.username`,
///   `legacy`, `pins`, `last`) changes its type or meaning, or goes away;
/// - the entry `last` names may no longer be renamed, signed out, or replaced with its pins by a
///   change of server.
///
/// New fields and more entries don't: both are kept.
const VERSION: u64 = 1;

/// The server signed in to last, if any.
pub fn read_last_server(data_dir: &Path) -> Option<String> {
    std::fs::read_to_string(data_dir.join(LAST_SERVER_FILE))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|url| !url.is_empty())
}

/// The address of the server this install's unnamed files belong to: the one signed in to last,
/// as every build writes it, else the list's [`ServerList::legacy_owner`].
pub fn legacy_address(data_dir: &Path) -> Option<String> {
    read_last_server(data_dir).or_else(|| {
        let list = ServerList::load(data_dir, None);
        list.legacy_owner().map(|entry| entry.url.clone())
    })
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
    /// The server that what this device keeps without naming one belongs to: the default push
    /// registration, and what an older build saved (bare user ids in the desktop's volume and
    /// mute maps, notification tags). It is the server the install already had: using another
    /// entry never gives it the flag. Only an entry made when none has it, or made in place of
    /// (or for another account on the address of) the one in use that has it, gets it. A later
    /// build may write `false` once nothing of that kind is left.
    #[serde(default)]
    pub legacy: bool,
    /// Off: this device raises no notification, sound or badge for this server. Its rows still
    /// show what is unread.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub notifications: bool,
    /// Being removed: what is left of it goes at the next start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removing: bool,
    /// The communities last listed there, so that they can be drawn while it can't be reached.
    /// Only kept while there are two or more servers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub communities: Vec<SavedCommunity>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn yes() -> bool {
    true
}

/// A community as the dock and "All" need it while its server can't be reached.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedCommunity {
    pub id: String,
    pub name: String,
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

/// Whether two spellings name one server's address.
pub fn same_address(one: &str, other: &str) -> bool {
    matches!((canonical(one), canonical(other)), (Some(a), Some(b)) if a == b)
}

fn canonical(url: &str) -> Option<String> {
    canonical_server_url(&split_server_input(url, ServerScheme::Https)).ok()
}

impl ServerList {
    pub fn entry(&self, url: &str) -> Option<&ServerEntry> {
        let index = self.find(&canonical(url)?, None)?;
        self.servers.get(index)
    }

    /// The entry that owns what this install keeps without naming a server. Several may say
    /// `legacy` (two accounts on one address, or a later build's file): the one in use, else the
    /// first.
    pub fn legacy_owner(&self) -> Option<&ServerEntry> {
        self.last_index()
            .map(|index| &self.servers[index])
            .filter(|entry| entry.legacy)
            .or_else(|| self.servers.iter().find(|entry| entry.legacy))
    }

    fn last_index(&self) -> Option<usize> {
        let last = self.last.as_ref()?;
        self.servers.iter().position(|entry| entry.id == *last)
    }

    /// The entry for `url` (canonical), signed in as `user_id` if a session says who: `last`
    /// unless it holds another account, else that account's, else the only one at the address.
    fn find(&self, url: &str, user_id: Option<&str>) -> Option<usize> {
        let user_of = |entry: &ServerEntry| entry.account.as_ref().map(|a| a.user_id.clone());
        let last = self.last_index().filter(|&index| {
            let entry = &self.servers[index];
            entry.url == url
                && (user_id.is_none() || user_of(entry).is_none_or(|u| Some(u.as_str()) == user_id))
        });
        last.or_else(|| {
            let user_id = user_id?;
            self.servers
                .iter()
                .position(|entry| entry.url == url && user_of(entry).as_deref() == Some(user_id))
        })
        .or_else(|| {
            let mut at = (0..self.servers.len()).filter(|&index| self.servers[index].url == url);
            at.next().filter(|_| at.next().is_none())
        })
    }

    /// Makes `url`'s entry the one in use (`last`). A new one takes the place of the entry that
    /// was, unless that is another account on the same address. `None`: no id could be made.
    fn select(&mut self, url: String, user_id: Option<&str>) -> Option<usize> {
        let index = match self.find(&url, user_id) {
            Some(index) => index,
            None => {
                let id = ServerId::random()?;
                // A change of server, or of account on it: what the one in use owned stays owned.
                let takes_over = self.last_index().is_some_and(|i| self.servers[i].legacy);
                if let Some(old) = self.last_index().filter(|&i| self.servers[i].url != url) {
                    let old = self.servers.remove(old);
                    self.pins.retain(|pin| pin.server != old.id);
                }
                self.servers.push(ServerEntry {
                    id,
                    url,
                    name: None,
                    account: None,
                    communities: Vec::new(),
                    legacy: takes_over || !self.servers.iter().any(|entry| entry.legacy),
                    notifications: true,
                    removing: false,
                    extra: Map::new(),
                });
                self.servers.len() - 1
            }
        };
        self.last = Some(self.servers[index].id.clone());
        Some(index)
    }

    /// `last` comes to name what `last-server` does. Several accounts there, none of them `last`:
    /// left for the session to say which.
    fn follow(&mut self, url: &str) -> bool {
        let Some(url) = canonical(url) else {
            return false;
        };
        let before = self.clone();
        if self.find(&url, None).is_some() || !self.servers.iter().any(|entry| entry.url == url) {
            self.select(url, None);
        }
        *self != before
    }

    /// A session on `url`. `name` of `None` leaves the name as it is.
    pub fn signed_in(
        &mut self,
        url: &str,
        user_id: &str,
        username: &str,
        name: Option<&str>,
    ) -> bool {
        let Some(url) = canonical(url) else {
            return false;
        };
        let before = self.clone();
        let Some(index) = self.select(url, Some(user_id)) else {
            return false;
        };
        let entry = &mut self.servers[index];
        // A server in use is not being removed. What was kept of the removed one isn't its own.
        if std::mem::take(&mut entry.removing) {
            entry.account = None;
            entry.communities.clear();
            entry.name = None;
        }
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
        *self != before
    }

    /// The session on `url` ended: the entry in use, if it is that address's, has no account.
    pub fn signed_out(&mut self, url: &str) -> bool {
        let index = self
            .last_index()
            .filter(|&index| canonical(url).as_deref() == Some(&self.servers[index].url));
        self.change(index, |entry| entry.account = None)
    }

    /// [`ServerList::signed_in`] for the entry `id`, on a server that isn't on screen: `last`
    /// stays as it is. An account other than the entry's takes its saved communities away.
    pub fn entry_signed_in(&mut self, id: &ServerId, user_id: &str, username: &str) -> bool {
        let index = self.servers.iter().position(|entry| entry.id == *id);
        self.change(index, |entry| {
            entry.removing = false;
            let same = entry.account.take().filter(|old| old.user_id == user_id);
            if same.is_none() {
                entry.communities.clear();
            }
            entry.account = Some(SavedAccount {
                user_id: user_id.to_owned(),
                username: username.to_owned(),
                extra: same.map(|old| old.extra).unwrap_or_default(),
            });
        })
    }

    /// The session of the entry `id` ended for good: no account, and nothing of its lists.
    pub fn entry_signed_out(&mut self, id: &ServerId) -> bool {
        let index = self.servers.iter().position(|entry| entry.id == *id);
        self.change(index, |entry| {
            entry.account = None;
            entry.communities.clear();
        })
    }

    /// What the entry `id` lists now.
    pub fn set_communities(&mut self, id: &ServerId, communities: Vec<SavedCommunity>) -> bool {
        let index = self.servers.iter().position(|entry| entry.id == *id);
        self.change(index, |entry| entry.communities = communities)
    }

    /// A server added beside the others: it takes no other's place and owns none of the files
    /// that name no server. `false` when the list has its id or its address already; an entry
    /// still being removed gives way.
    pub fn add(&mut self, id: ServerId, url: &str, name: Option<&str>) -> bool {
        let Some(url) = canonical(url) else {
            return false;
        };
        if self
            .servers
            .iter()
            .any(|entry| entry.id == id || (entry.url == url && !entry.removing))
        {
            return false;
        }
        for old in self.removing_at(&url) {
            self.remove(&old);
        }
        self.servers.push(ServerEntry {
            id,
            url,
            name: name.map(str::to_owned),
            account: None,
            communities: Vec::new(),
            legacy: false,
            notifications: true,
            removing: false,
            extra: Map::new(),
        });
        true
    }

    /// The entries at `url` (canonical) still being removed.
    fn removing_at(&self, url: &str) -> Vec<ServerId> {
        self.servers
            .iter()
            .filter(|entry| entry.removing && entry.url == url)
            .map(|entry| entry.id.clone())
            .collect()
    }

    /// Takes the entry `id` out, with its pins. `last` comes to name another, if there is one.
    pub fn remove(&mut self, id: &ServerId) -> bool {
        let Some(index) = self.servers.iter().position(|entry| entry.id == *id) else {
            return false;
        };
        self.servers.remove(index);
        self.pins.retain(|pin| pin.server != *id);
        if self.last.as_ref() == Some(id) {
            self.last = self.servers.first().map(|entry| entry.id.clone());
        }
        true
    }

    /// The name of the entry `id`, or none.
    pub fn set_entry_name(&mut self, id: &ServerId, name: Option<&str>) -> bool {
        let index = self.servers.iter().position(|entry| entry.id == *id);
        self.change(index, |entry| entry.name = name.map(str::to_owned))
    }

    /// The name of `url`'s entry, or none.
    pub fn set_name(&mut self, url: &str, name: Option<&str>) -> bool {
        let index = canonical(url).and_then(|url| self.find(&url, None));
        self.change(index, |entry| entry.name = name.map(str::to_owned))
    }

    fn change(&mut self, index: Option<usize>, change: impl FnOnce(&mut ServerEntry)) -> bool {
        let Some(entry) = index.and_then(|index| self.servers.get_mut(index)) else {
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
    if !(changed || list.unsaved) {
        return;
    }
    let saved = !list.read_only
        && match list.save(data_dir) {
            Ok(()) => true,
            Err(error) => {
                log::warn!("cannot save the server list: {error}");
                false
            }
        };
    // Kept for this process until it can be written, so that its ids stay the same.
    let mut unsaved = unsaved_lists();
    if saved {
        unsaved.remove(data_dir);
    } else {
        list.unsaved = true;
        unsaved.insert(data_dir.to_owned(), list);
    }
}

/// The lists that couldn't be written, by data directory.
static UNSAVED: Mutex<BTreeMap<PathBuf, ServerList>> = Mutex::new(BTreeMap::new());

fn unsaved_lists() -> MutexGuard<'static, BTreeMap<PathBuf, ServerList>> {
    UNSAVED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// At each start, before anything signs in: the list comes to name the server `last-server`
/// does. `name` gives what this device calls an address, if it calls it anything.
pub fn start(data_dir: &Path, name: impl FnOnce(&str) -> Option<String>) {
    update(data_dir, |list, last_server| {
        let Some(url) = last_server else {
            return false;
        };
        let mut changed = list.follow(url);
        if let Some(name) = name(url) {
            changed |= list.set_name(url, Some(&name));
        }
        changed
    });
}

/// Writes what `core`'s session on `url` says now: signed in, or signed out for good, which is a
/// sign-out or a session the server ended (core has a reason for both). A restore that couldn't
/// reach the server, or couldn't read the secret store, changes nothing. The session is read
/// inside the write lock, so of two calls the later one has the last word. `name` is what the
/// person typed for this server; without one the server's own is used.
pub fn record_session(data_dir: &Path, core: &crate::Core, url: &str, name: Option<&str>) {
    write_session(data_dir, core, url, name, None);
}

/// [`record_session`] for a running server the app already calls `id`: an entry it has to make
/// gets that id, so that the list and what the app keys by it agree.
pub fn record_session_as(
    data_dir: &Path,
    id: &ServerId,
    core: &crate::Core,
    url: &str,
    name: Option<&str>,
) {
    write_session(data_dir, core, url, name, Some(id));
}

fn write_session(
    data_dir: &Path,
    core: &crate::Core,
    url: &str,
    name: Option<&str>,
    preferred: Option<&ServerId>,
) {
    update(data_dir, |list, _| match core.session() {
        SessionState::SignedIn { me } => {
            let own = core
                .server_info()
                .filter(|info| canonical(&info.url) == canonical(url))
                .and_then(|info| info.name);
            // One still being removed is a new server again, under the id the app has for it.
            let new = list.entry(url).is_none_or(|entry| entry.removing);
            let changed = list.signed_in(url, &me.id, &me.username, name.or(own.as_deref()));
            if let Some(id) = preferred.filter(|_| new)
                && !list.servers.iter().any(|entry| entry.id == *id)
                && let Some(index) = list.last_index()
            {
                list.servers[index].id = id.clone();
                list.last = Some(id.clone());
            }
            changed
        }
        SessionState::SignedOut => core.last_sign_out().is_some() && list.signed_out(url),
        SessionState::SigningIn | SessionState::SignInFailed { .. } => false,
    });
}

/// [`record_session`] for the entry `id`, which isn't the one on screen: `last` and
/// `last-server` stay the on-screen server's.
pub fn record_entry_session(data_dir: &Path, core: &crate::Core, id: &ServerId) {
    update(data_dir, |list, _| match core.session() {
        SessionState::SignedIn { me } => list.entry_signed_in(id, &me.id, &me.username),
        SessionState::SignedOut => core.last_sign_out().is_some() && list.entry_signed_out(id),
        SessionState::SigningIn | SessionState::SignInFailed { .. } => false,
    });
}

/// Adds a server that just signed in beside the others ([`ServerList::add`]). Returns the ids of
/// entries still being removed that gave way to it, for the caller to delete their files.
pub fn add_server(data_dir: &Path, id: &ServerId, url: &str, name: Option<&str>) -> Vec<ServerId> {
    let mut replaced = Vec::new();
    update(data_dir, |list, _| {
        replaced = canonical(url).map_or_else(Vec::new, |url| list.removing_at(&url));
        list.add(id.clone(), url, name)
    });
    replaced
}

/// Marks the entry `id` as being removed, so that a start that finds it finishes the removal.
pub fn record_removing(data_dir: &Path, id: &ServerId) {
    update(data_dir, |list, _| {
        let index = list.servers.iter().position(|entry| entry.id == *id);
        list.change(index, |entry| entry.removing = true)
    });
}

/// The entry `id` is gone.
pub fn record_removed(data_dir: &Path, id: &ServerId) {
    update(data_dir, |list, _| list.remove(id));
}

/// This device's notification switch for the entry `id`.
pub fn record_notifications(data_dir: &Path, id: &ServerId, on: bool) {
    update(data_dir, |list, _| {
        let index = list.servers.iter().position(|entry| entry.id == *id);
        list.change(index, |entry| entry.notifications = on)
    });
}

/// The dock's pins, in their order.
pub fn record_pins(data_dir: &Path, pins: Vec<Pin>) {
    update(data_dir, |list, _| {
        let changed = list.pins != pins;
        list.pins = pins;
        changed
    });
}

/// Renames the entry `id`, or takes its name away.
pub fn rename_entry(data_dir: &Path, id: &ServerId, name: Option<&str>) {
    update(data_dir, |list, _| list.set_entry_name(id, name));
}

/// Keeps the entry `id`'s community names for when it can't be reached.
pub fn record_communities(data_dir: &Path, id: &ServerId, communities: Vec<SavedCommunity>) {
    update(data_dir, |list, _| list.set_communities(id, communities));
}

/// One server as a notification names it.
#[derive(Debug, Clone, PartialEq)]
pub struct KnownServer {
    pub id: ServerId,
    pub url: String,
    /// [`ServerList::legacy_owner`]: it owns what names no server.
    pub legacy: bool,
}

/// Every server the list has. Without a list yet (the first run after the update, or a push that
/// started the process), it is made from `last-server` and saved first, so its ids stay.
pub fn known_servers(data_dir: &Path) -> Vec<KnownServer> {
    let load = || ServerList::load(data_dir, read_last_server(data_dir).as_deref());
    // Only then: a list a session just changed must not follow `last-server` back.
    if !data_dir.join(SERVERS_FILE).exists() || load().unsaved {
        start(data_dir, |_| None);
    }
    let list = load();
    let owner = list.legacy_owner().map(|entry| entry.id.clone());
    list.servers
        .into_iter()
        .map(|entry| KnownServer {
            legacy: owner.as_ref() == Some(&entry.id),
            id: entry.id,
            url: entry.url,
        })
        .collect()
}

/// The server at `url`, adding it as a sign-in there would if the list doesn't have it: a
/// session's notifications can be posted before [`record_session`] has run.
pub fn known_server(data_dir: &Path, url: &str) -> Option<KnownServer> {
    let url = canonical(url)?;
    let at = || {
        // Of two accounts on one address, the one that owns what names no server.
        let mut at: Vec<_> = known_servers(data_dir)
            .into_iter()
            .filter(|server| server.url == url)
            .collect();
        at.sort_by_key(|server| !server.legacy);
        at.into_iter().next()
    };
    at().or_else(|| {
        update(data_dir, |list, _| list.follow(&url));
        at()
    })
}

/// `url`'s session was ended by the app itself, which is about to point `core` elsewhere.
pub fn record_sign_out(data_dir: &Path, url: &str) {
    update(data_dir, |list, _| list.signed_out(url));
}

/// Renames `url`'s entry, or takes its name away.
pub fn rename(data_dir: &Path, url: &str, name: Option<&str>) {
    update(data_dir, |list, _| list.set_name(url, name));
}
