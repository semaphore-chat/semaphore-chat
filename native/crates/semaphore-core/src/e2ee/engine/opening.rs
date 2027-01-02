//! The engine's part in opening sealed messages: it asks for the keys that are wanted, checks
//! them, tells the rules what their headers say, and keeps the lists that takes.
//!
//! The keys are asked for in a slot of their own, beside the server's. Headers whose writer's
//! own head no list here has are kept, and given to the rules again once one does.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use semaphore_e2ee::rules::{Event, Head, Opening as Opens, Seals, Status};
use semaphore_e2ee::{Kind, List, SealSecret};
use semaphore_wire::types as wire;
use tokio::time::Instant;

use super::{Answered, Pending, Refusal, RetryKey, Run, answered, refusal, user_id};
use crate::backend::E2eeCallError;
use crate::cache::keys;
use crate::client::State;
use crate::e2ee::chat::keys::{Again, Book, KeyState, ParkedHeaders, Served, chat_id, read_key};
use crate::e2ee::chat::opened::Closed;
use crate::lifecycle::ConnectionState;

/// The most refs in one request (the server's limit).
const REFS_PER_REQUEST: usize = 100;
/// News about lists or this device is joined over this long before waiting keys are tried again.
const JOIN: Duration = Duration::from_millis(250);

/// A key's name: the chat and the ref.
type Name = (String, String);

type Brought = (Vec<Name>, Result<Vec<wire::EeKeyDto>, E2eeCallError>);

/// What waiting keys depend on.
#[derive(PartialEq)]
struct News {
    status: Status,
    keys: bool,
    heads: Vec<(String, Head)>,
}

#[derive(Default)]
pub(super) struct Opening {
    call: Option<Pending<Brought>>,
    asking: HashSet<Name>,
    /// Keys the server gave, not yet settled.
    held: BTreeMap<Name, wire::EeKeyDto>,
    pub(super) book: Book,
    parked: ParkedHeaders,
    /// Writers whose lists were asked for because of a key, and are not here yet.
    pub(super) awaiting: HashSet<String>,
    /// Writers whose lists were asked for already: once until something is new.
    looked: HashSet<String>,
    /// Headers the rules have heard whole, by name.
    told: HashSet<Name>,
    /// Seals reported as bad, by ref and seal.
    reported: HashSet<(String, String)>,
    news: Option<News>,
    /// What was last said of whether this device may open.
    may_open: Option<bool>,
    /// Held keys that nothing can settle for now.
    stuck: BTreeSet<Name>,
    /// What was last said of whether a key can come.
    coming: Option<BTreeSet<Name>>,
    again_at: Option<Instant>,
}

impl Opening {
    pub(super) async fn call(&mut self) -> Brought {
        super::finished(&mut self.call).await
    }

    pub(super) fn forget(&mut self) {
        self.call = None;
        self.asking.clear();
        self.held.clear();
        self.stuck.clear();
    }

    pub(super) fn again_at(&self) -> Option<Instant> {
        self.again_at
    }
}

impl State {
    /// The other person of a DM as the list of chats has it; `None` for a group or a chat that
    /// is not in it.
    pub(super) fn dm_other(&self, chat: &str) -> Option<String> {
        let groups = self.cache.dm_groups(&keys::op(keys::DMS))?;
        other_in(groups, chat, self.me_id())
    }
}

/// The other person of `chat`, if these chats have it as a DM of two people.
pub(super) fn other_in(
    groups: &[wire::DmGroupResponseDto],
    chat: &str,
    me: &str,
) -> Option<String> {
    let group = groups.iter().find(|g| g.id == chat && !g.is_group)?;
    let mut others = group.members.iter().filter(|m| m.user_id != me);
    let other = others.next()?.user_id.clone();
    others.next().is_none().then_some(other)
}

impl Run<'_> {
    /// A person's lists were read and what the rules made of them is stored.
    pub(super) fn lists_stored(&mut self, user: &str, lists: &[List]) {
        let state = self.device.as_ref().map(|device| &device.state);
        self.opening.book.add(user, lists, |list| {
            state.is_some_and(|state| state.accepts(list))
        });
        self.opening.awaiting.remove(user);
        self.served_lists(user, lists);
        if let Ok(id) = uuid::Uuid::parse_str(user) {
            self.retries.done(RetryKey::Lists(id));
        }
    }

    /// Something may be new on the server: what is waited for is tried again.
    pub(super) fn retry_keys(&mut self) {
        self.opening.looked.clear();
        let epoch = self.key.epoch;
        self.core.write(|state, _| {
            if state.session_epoch == epoch {
                state.retry_waiting_keys();
            }
        });
    }

    /// All there is to do for opening that needs no answer.
    pub(super) async fn open_wanted(&mut self) {
        if self.device.is_none() {
            // The account opened next is looked at anew. A time left behind would be past for
            // good, and the run would never wait again.
            self.opening.news = None;
            self.opening.again_at = None;
            return;
        }
        // A save that fails forgets the device, which makes all of it news again.
        if self.watch_for_news() && !self.give_parked().await {
            return;
        }
        self.take_held().await;
        self.ask_keys();
    }

    /// Tells the rows whether this device may open: the rules' answer for a key it can read.
    pub(super) fn say_may_open(&mut self) {
        let Some(device) = &self.device else {
            return;
        };
        let readable = Seals {
            author_known: true,
            sealed: true,
            too_new: false,
            damaged: false,
        };
        let may = device.state.opening("", readable) == Opens::Open;
        if self.opening.may_open == Some(may) {
            return;
        }
        self.opening.may_open = Some(may);
        let epoch = self.key.epoch;
        self.core.write(|state, _| {
            if state.session_epoch == epoch {
                state.set_may_open(may);
            }
        });
    }

    /// Tells the pages whether a key can come now: this device has keys and may open, there is
    /// a connection, and the request for keys is not in its pause after a failure. The keys
    /// named are held here and can't be settled for now.
    pub(super) fn say_keys_coming(&mut self, working: bool) {
        let can = working
            && !self.off
            && self.device.as_ref().is_some_and(|d| d.keys().is_some())
            && self.opening.may_open == Some(true)
            && self.retries.due(RetryKey::Keys)
            && self
                .core
                .read(|state| state.connection == ConnectionState::Connected);
        let coming = can.then(|| self.opening.stuck.clone());
        if self.opening.coming == coming {
            return;
        }
        self.opening.coming.clone_from(&coming);
        let epoch = self.key.epoch;
        self.core.write(|state, _| {
            if state.session_epoch == epoch {
                state.set_keys_coming(coming);
            }
        });
    }

    /// Gives the parked headers to the rules again: one whose writer's
    /// head a list now has counts whole, the heads it names for the other person too. False if
    /// the state could not be stored.
    ///
    /// Asked before a message is let go: a claim about my own list holds every chat.
    pub(super) async fn give_parked(&mut self) -> bool {
        for parked in self.opening.parked.all() {
            let Some(device) = &self.device else {
                return false;
            };
            match parked.again(&device.state, &self.opening.book) {
                Again::Wait => continue,
                Again::Heard(fact) => {
                    if !self.change(Event::Header(fact)).await {
                        return false;
                    }
                    self.opening.told.insert(parked.name());
                }
                Again::Refused => {}
            }
            self.opening.parked.remove(&parked);
        }
        true
    }

    /// Looks whether lists or this device changed: then the waiting keys are tried again, and
    /// the removed devices are told. True if something did.
    fn watch_for_news(&mut self) -> bool {
        let Some(device) = &self.device else {
            return false;
        };
        let news = News {
            status: device.state.own().status,
            keys: device.keys().is_some(),
            heads: self.opening.book.heads(&device.state),
        };
        let new = self.opening.news.as_ref() != Some(&news);
        if new {
            self.opening.news = Some(news);
            self.opening.again_at.get_or_insert(Instant::now() + JOIN);
            self.publish_removed();
        }
        if self.opening.again_at.is_some_and(|at| at <= Instant::now()) {
            self.opening.again_at = None;
            let epoch = self.key.epoch;
            self.core.write(|state, _| {
                if state.session_epoch == epoch {
                    state.retry_waiting_keys();
                }
            });
        }
        new
    }

    /// The devices the lists of the people known here say are removed.
    fn publish_removed(&self) {
        let Some(device) = &self.device else {
            return;
        };
        let state = &device.state;
        let mut users: BTreeSet<String> = self.opening.book.users().cloned().collect();
        for chat in state.chat_ids() {
            users.extend(state.chat(&chat).map(|chat| chat.with.clone()));
        }
        users.insert(self.who.user().to_owned());
        let removed: HashSet<(String, String)> = users
            .iter()
            .filter_map(|user| Some((user, state.person(user)?)))
            .flat_map(|(user, person)| {
                let entries = person.lists.iter().flat_map(|list| &list.entries);
                entries
                    .filter(|entry| entry.kind == Kind::Remove)
                    .map(|entry| (user.clone(), entry.device.clone()))
            })
            .collect();
        let epoch = self.key.epoch;
        self.core.write(|state, _| {
            if state.session_epoch == epoch {
                state.set_removed_devices(removed);
            }
        });
    }

    fn ask_keys(&mut self) {
        let can = self.device.as_ref().is_some_and(|d| d.keys().is_some());
        if !can || self.opening.call.is_some() || !self.retries.due(RetryKey::Keys) {
            return;
        }
        let (asking, held) = (&self.opening.asking, &self.opening.held);
        let epoch = self.key.epoch;
        let mut refs: BTreeSet<String> = BTreeSet::new();
        let names: Vec<Name> = self.core.read(|state| {
            if state.session_epoch != epoch {
                return Vec::new();
            }
            state
                .sealed
                .wanted()
                .filter(|name| !asking.contains(*name) && !held.contains_key(*name))
                .filter(|(_, key)| {
                    (refs.len() < REFS_PER_REQUEST && refs.insert(key.clone()))
                        || refs.contains(key)
                })
                .cloned()
                .collect()
        });
        if names.is_empty() {
            return;
        }
        self.opening.asking.extend(names.iter().cloned());
        self.core.write(|state, _| {
            if state.session_epoch == epoch {
                state.asking_keys(&names);
            }
        });
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        let refs: Vec<String> = refs.into_iter().collect();
        self.opening.call = Some(Box::pin(async move {
            (names, answered(backend.e2ee_keys(&session, refs)).await)
        }));
    }

    pub(super) async fn keys_brought(&mut self, (names, result): Brought) {
        self.opening.asking.clear();
        match result {
            Ok(rows) => {
                self.retries.done(RetryKey::Keys);
                let by_ref: HashMap<&str, &wire::EeKeyDto> =
                    rows.iter().map(|row| (row.ref_.as_str(), row)).collect();
                for name in names {
                    match by_ref.get(name.1.as_str()) {
                        Some(row) => {
                            self.opening.held.insert(name, (*row).clone());
                        }
                        // Not stored, or not mine to read.
                        None => self.settle(name, KeyState::Closed(Closed::Waiting)),
                    }
                }
            }
            Err(error) => {
                if matches!(
                    error,
                    E2eeCallError::SessionChanged | E2eeCallError::NotSent
                ) {
                    self.core.read(|state| state.e2ee.wake());
                }
                if let Refusal::Off = refusal(&error) {
                    self.off = true;
                } else {
                    self.retries.fail(RetryKey::Keys);
                }
            }
        }
    }

    fn settle(&mut self, name: Name, key: KeyState) {
        self.opening.held.remove(&name);
        let epoch = self.key.epoch;
        self.core.write(|state, _| {
            if state.session_epoch == epoch {
                state.settle_key(name, key);
            }
        });
    }

    /// The other person a header and its seal are checked against: the rules' record of the chat
    /// and the list of chats, which must not differ. `None` while neither names one.
    fn other_of(&self, chat: &str) -> Option<String> {
        let held = self
            .device
            .as_ref()
            .and_then(|device| device.state.chat(chat))
            .map(|chat| chat.with.clone())
            .filter(|with| !with.is_empty());
        let (listed, known) = self.core.read(|state| {
            let known = state.cache.dm_groups(&keys::op(keys::DMS)).is_some();
            (state.dm_other(chat), known)
        });
        if !known {
            self.core
                .write(|state, _| state.ensure_query(keys::op(keys::DMS)));
        }
        match (held, listed) {
            (Some(held), Some(listed)) => (held == listed).then_some(held),
            (held, listed) => held.or(listed),
        }
    }

    async fn take_held(&mut self) {
        let names: Vec<Name> = self.opening.held.keys().cloned().collect();
        self.opening.stuck.clear();
        for name in names {
            if !self.take_key(name).await {
                return;
            }
        }
    }

    /// One key the server gave. False if the state could not be stored.
    async fn take_key(&mut self, name: Name) -> bool {
        let me = self.who.user().to_owned();
        let Some(with) = self.other_of(&name.0) else {
            // With the list of chats here, waiting does not help; without it, it comes.
            let listed = self
                .core
                .read(|state| state.cache.dm_groups(&keys::op(keys::DMS)).is_some());
            if listed {
                self.opening.stuck.insert(name);
            }
            return true;
        };
        let (Some(device), Some(row)) = (&self.device, self.opening.held.get(&name)) else {
            return false;
        };
        let (Some(chat), Some(my_id), Some(with_id)) =
            (chat_id(&name.0), user_id(&me), user_id(&with))
        else {
            self.settle(name, KeyState::Closed(Closed::Damaged));
            return true;
        };
        let pair = device.keys();
        let present = pair.map(|pair| (pair.device(), pair.seal_secret()));
        let earlier = device.old_keys().iter();
        let mine: Vec<(String, SealSecret)> = present
            .into_iter()
            .chain(earlier.map(|old| (old.device(), old.seal_secret())))
            .collect();
        let read = read_key(&Served {
            state: &device.state,
            book: &self.opening.book,
            chat,
            me: my_id,
            with: with_id,
            key_ref: &name.1,
            row,
            mine: &mine,
        });
        if let Some(writer) = &read.lacks_list {
            if self.opening.awaiting.contains(writer) {
                // A reading of the writer's lists that failed waits for its next try.
                let reading = match uuid::Uuid::parse_str(writer) {
                    _ if *writer == me => RetryKey::Sync,
                    Ok(id) => RetryKey::Lists(id),
                    Err(_) => RetryKey::Keys,
                };
                if !self.retries.due(reading) {
                    self.opening.stuck.insert(name);
                }
                return true;
            }
            if self.opening.looked.insert(writer.clone()) {
                self.opening.awaiting.insert(writer.clone());
                if *writer == me {
                    self.need_sync = true;
                } else {
                    self.others.insert(writer.clone());
                }
                return true;
            }
        }
        // One that is kept for its writer's head has been heard as far as it can be.
        if let Some(fact) = read.header
            && !self.opening.told.contains(&name)
            && !read
                .parked
                .as_ref()
                .is_some_and(|parked| self.opening.parked.holds(parked))
        {
            if !self.change(Event::Header(fact)).await {
                return false;
            }
            match read.parked {
                Some(parked) => self.opening.parked.add(parked),
                None => {
                    self.opening.told.insert(name.clone());
                }
            }
        }
        if let Some(seal) = read.bad_seal
            && !self
                .opening
                .reported
                .contains(&(name.1.clone(), seal.clone()))
        {
            let key = name.1.clone();
            if !self.change(Event::BadSeal { key }).await {
                return false;
            }
            self.opening.reported.insert((name.1.clone(), seal));
        }
        let Some(device) = &self.device else {
            return false;
        };
        let is = device.state.opening(&name.1, read.seals);
        let key = match (is, read.key) {
            (Opens::Open, Some(key)) => KeyState::Open(Arc::new(key)),
            (Opens::TooNew, _) => KeyState::Closed(Closed::TooNew),
            (Opens::Damaged, _) => KeyState::Closed(Closed::Damaged),
            _ => KeyState::Closed(Closed::Waiting),
        };
        self.settle(name, key);
        true
    }

    /// Deletes my seal of a key, so that another of my devices makes it again.
    pub(super) fn delete_seal(&mut self, task: u64, key: String) {
        let Some(own) = self.device.as_ref().map(|d| d.state.own().device.clone()) else {
            return;
        };
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_delete_seal(&session, key, own);
            let result = match answered(call).await {
                Err(E2eeCallError::Failed {
                    status: Some(404), ..
                }) => Ok(()),
                result => result,
            };
            Answered::SealDeleted { task, result }
        }));
    }
}
