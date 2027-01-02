//! The engine's part in a chat's records: it reads them, signs and posts one that was asked for,
//! and hands back what a server has lost. The rules decide everything.
//!
//! All of it goes through the one server slot, so that no two readings of lists or records are
//! applied in the wrong order. One request there reads or posts the records and then, where
//! needed, reads the other person's lists; both are applied when it is back.
//!
//! A post counts towards a pause for its chat, or its person, and its kind, which only a log or
//! a list longer than any seen ends: a server can't make this device post in a loop.

use std::time::Duration;

use semaphore_e2ee::base64url;
use semaphore_e2ee::rules::{Action, Answer, Event, Head, Mode, Point, Rest, Status, Task};
use semaphore_e2ee::{List, from_base64url, rules::read_records};
use semaphore_wire::types as wire;
use serde_json::json;
use tokio::time::timeout;

use super::opening::other_in;
use super::taps::within;
use super::{Answered, Refusal, RetryKey, Run, device_todo, refusal, user_id};
use crate::backend::{Backend, E2eeCallError, E2eeSession};
use crate::cache::keys;
use crate::e2ee::account::Device;
use crate::e2ee::chat::gate;
use crate::e2ee::chat::keys::chat_id;
use crate::e2ee::chat::records::{PER_REQUEST, ToRead, entries_after, sign};
use crate::e2ee::tap::Claim;
use crate::model::{E2eeAnswer, RecordPoint};

pub(super) type Chats = ToRead;

/// The longest a tap waits for the list of chats.
const LIST_LIMIT: Duration = Duration::from_secs(1);
/// The longest one call about a chat may take.
const CHAT_CALL: Duration = Duration::from_secs(10);

/// What the posts of a task wait by, beside the task itself.
pub(super) fn pause_of(task: &Task) -> RetryKey {
    match &task.action {
        Action::HandBackEntries { user, .. } => {
            uuid::Uuid::parse_str(user).map_or(RetryKey::Task(task.id), RetryKey::Entries)
        }
        Action::HandBackList { .. } => RetryKey::HandList,
        _ => RetryKey::Task(task.id),
    }
}

/// What one request about chats brought.
pub(super) enum Brought {
    /// A chat's records, read or posted to.
    Records {
        chat: String,
        other: String,
        /// The task that posted, and why the post was refused.
        posted: Option<(u64, Option<E2eeCallError>)>,
        records: Option<Result<wire::DmEncryptionDto, E2eeCallError>>,
        /// The other person's lists, where they were read.
        lists: Option<Result<Vec<wire::EeDeviceListDto>, E2eeCallError>>,
    },
    /// A list, or entries of one, were given back to the server.
    HandedBack {
        pause: RetryKey,
        user: String,
        result: Result<(), E2eeCallError>,
    },
}

impl Brought {
    pub(super) fn error(&self) -> Option<&E2eeCallError> {
        match self {
            Self::Records {
                posted, records, ..
            } => posted
                .as_ref()
                .and_then(|(_, error)| error.as_ref())
                .or_else(|| records.as_ref().and_then(|records| records.as_ref().err())),
            Self::HandedBack { result, .. } => result.as_ref().err(),
        }
    }
}

fn code(error: &E2eeCallError) -> Option<&str> {
    match error {
        E2eeCallError::Failed { code, .. } => code.as_deref(),
        _ => None,
    }
}

/// Posts `records` if there are any, reads what the server then has, and the other person's
/// lists if `lists_of` names them.
async fn ask_records(
    backend: &dyn Backend,
    session: &E2eeSession,
    chat: String,
    other: String,
    post: Option<(u64, Vec<String>)>,
    lists_of: Option<uuid::Uuid>,
) -> Brought {
    let mut read = true;
    let mut posted = None;
    let mut records = None;
    if let Some((task, new)) = post {
        let call = backend.e2ee_post_records(session, chat.clone(), new);
        match within(CHAT_CALL, call).await {
            Ok(now) => {
                posted = Some((task, None));
                records = Some(Ok(now));
                read = false;
            }
            // Another record came first: what there is now is read.
            Err(error) if code(&error) == Some("E2EE_CHANGE_STALE") => posted = Some((task, None)),
            Err(error) => {
                posted = Some((task, Some(error)));
                read = false;
            }
        }
    }
    if read {
        let call = backend.e2ee_records(session, chat.clone());
        records = Some(within(CHAT_CALL, call).await);
    }
    let lists = match lists_of {
        Some(id) if matches!(records, Some(Ok(_))) => {
            let call = backend.e2ee_controller_get_lists(session, Some(vec![id]));
            Some(within(CHAT_CALL, call).await)
        }
        _ => None,
    };
    Brought::Records {
        chat,
        other,
        posted,
        records,
        lists,
    }
}

/// Who a chat is with, for reading and posting.
enum Other {
    Is(String),
    /// The list of chats is not here yet.
    Unknown,
    /// No DM of two people that this account is in.
    Nobody,
}

impl Run<'_> {
    /// Takes the chats that screens showed and that the server spoke of, and on a new connection
    /// every open one.
    pub(super) fn take_chat_news(&mut self, joins: u64) {
        let joined = self.chats.joins.replace(joins) != Some(joins);
        if joined {
            // What was asked on an earlier connection doesn't count for this one.
            self.chats.asked = None;
        }
        let (news, open) = self.core.read(|state| {
            let mut chats = state.e2ee.chats();
            let open: Vec<String> = chats.open().filter(|_| joined).cloned().collect();
            (chats.take_news(), open)
        });
        for chat in news.into_iter().chain(open) {
            if let Ok(id) = uuid::Uuid::parse_str(&chat) {
                if self.chats.asked.as_deref() == Some(chat.as_str()) {
                    self.chats.asked = None;
                }
                self.retries.done(RetryKey::Records(id));
                self.chats.wanted.insert(chat);
            }
        }
        // Chats the list of chats has by now.
        let (wanted, unlisted) = (&mut self.chats.wanted, &mut self.chats.unlisted);
        self.core.read(|state| {
            unlisted.retain(|chat| {
                let listed = state.dm_other(chat).is_some();
                if listed {
                    wanted.insert(chat.clone());
                }
                !listed
            });
        });
    }

    /// The person this device holds the chat with.
    fn held_with(&self, chat: &str) -> Option<String> {
        let held = self.device.as_ref()?.state.chat(chat)?;
        (!held.with.is_empty()).then(|| held.with.clone())
    }

    fn other_in(&self, chat: &str) -> Other {
        if let Some(held) = self.held_with(chat) {
            return Other::Is(held);
        }
        let (listed, known) = self.core.read(|state| {
            let known = state.cache.dm_groups(&keys::op(keys::DMS)).is_some();
            (state.dm_other(chat), known)
        });
        match listed {
            Some(other) => Other::Is(other),
            None if known => Other::Nobody,
            None => {
                self.core
                    .write(|state, _| state.ensure_query(keys::op(keys::DMS)));
                Other::Unknown
            }
        }
    }

    /// Someone waits for a chat with a turn under way, and for the one shown last.
    fn waited_for(&self, chat: &str) -> bool {
        self.turning(chat).is_some()
            || self
                .core
                .read(|state| state.e2ee.chats().newest().is_some_and(|new| new == chat))
    }

    /// Reads one chat that a task of the rules asks for, or that is wanted: of those only the
    /// ones someone waits for, unless `all`. True if a request was started.
    pub(super) fn read_chat(&mut self, all: bool) -> bool {
        let asked = device_todo(&self.device)
            .iter()
            .filter_map(|task| match &task.action {
                Action::FetchRecords { chat } => Some(chat.clone()),
                _ => None,
            });
        let mut chats: Vec<String> = asked.collect();
        let wanted = self.chats.wanted.iter();
        let wanted = wanted.filter(|chat| all || self.waited_for(chat));
        chats.extend(wanted.cloned());
        for chat in chats {
            let Ok(id) = uuid::Uuid::parse_str(&chat) else {
                self.chats.wanted.remove(&chat);
                continue;
            };
            if !self.retries.due(RetryKey::Records(id)) {
                continue;
            }
            match self.other_in(&chat) {
                Other::Is(other) => {
                    self.start_records(chat, other, None);
                    return true;
                }
                Other::Unknown => self.retries.fail(RetryKey::Records(id)),
                Other::Nobody => self.chats.put_by(chat),
            }
        }
        false
    }

    fn start_records(&mut self, chat: String, other: String, post: Option<(u64, Vec<String>)>) {
        let lacks = self.opening.book.all(&other).is_empty() || self.chats.again.contains(&chat);
        let lists_of = uuid::Uuid::parse_str(&other).ok().filter(|_| lacks);
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.chats.asked = Some(chat.clone());
        self.server = Some(Box::pin(async move {
            let brought = ask_records(&*backend, &session, chat, other, post, lists_of).await;
            Answered::Chat(Box::new(brought))
        }));
    }

    /// Carries out a task that posts to a chat or hands something back. True if something was
    /// done at once.
    pub(super) async fn chat_task(&mut self, task: &Task) -> bool {
        match &task.action {
            Action::SignRecord { chat, on, after } => {
                self.sign_record(task.id, chat, *on, after.as_ref()).await
            }
            Action::HandBackRecords { chat, from } => {
                self.hand_back_records(task.id, chat, *from).await
            }
            Action::HandBackEntries { user, head, from } => {
                self.hand_back_entries(task.id, user, head, *from).await
            }
            Action::HandBackList { head, .. } => {
                self.hand_back_list(task.id, head);
                false
            }
            _ => false,
        }
    }

    async fn sign_record(
        &mut self,
        task: u64,
        chat: &str,
        on: bool,
        after: Option<&Point>,
    ) -> bool {
        let Ok(id) = uuid::Uuid::parse_str(chat) else {
            self.retries.hold(RetryKey::Task(task));
            return false;
        };
        if !self.keys_usable() || !self.retries.due(RetryKey::Sign(id)) {
            return false;
        }
        let Some(other) = self.held_with(chat) else {
            return false;
        };
        let Some(device) = &self.device else {
            return false;
        };
        if !self.holds(chat, after) {
            // Named but not held: read first.
            self.chats.wanted.insert(chat.to_owned());
            return false;
        }
        let Some(keys) = device.keys() else {
            return false;
        };
        let people = user_id(self.who.user()).zip(user_id(&other));
        let record = chat_id(chat)
            .zip(people)
            .and_then(|(chat, people)| sign(&keys.signing_key(), chat, people, after, on));
        let Some(record) = record else {
            let why = "not_written".to_owned();
            return self.change(Event::Failed { id: task, why }).await;
        };
        self.start_records(chat.to_owned(), other, Some((task, vec![record])));
        false
    }

    /// Whether the record that another is to follow is held, at its place.
    fn holds(&self, chat: &str, after: Option<&Point>) -> bool {
        after.is_none_or(|after| {
            let held = self.device.as_ref().and_then(|d| d.state.chat(chat));
            let at = usize::try_from(after.number)
                .ok()
                .and_then(|n| n.checked_sub(1));
            at.and_then(|at| held?.records.get(at))
                .is_some_and(|held| held.hash == after.hash)
        })
    }

    /// A turn that builds on a record the server's reading does not have can't be signed: it
    /// fails, and the person can ask again.
    async fn end_lost_turn(&mut self, chat: &str) {
        let lost = device_todo(&self.device)
            .iter()
            .find(|task| {
                matches!(&task.action, Action::SignRecord { chat: of, after, .. }
                    if of == chat && !self.holds(of, after.as_ref()))
            })
            .map(|task| task.id);
        if let Some(id) = lost {
            let why = "not_written".to_owned();
            self.change(Event::Failed { id, why }).await;
        }
    }

    /// The server's newest list of `user`, as read now. One longer than any before ends the
    /// pauses of handing back to that person: any other can be had at will.
    pub(super) fn served_lists(&mut self, user: &str, lists: &[List]) {
        let newest = lists
            .iter()
            .map(|l| (u64::from(l.generation()), l.number()));
        let Some(newest) = newest.max() else {
            return;
        };
        let before = self.chats.served.get(user);
        if before.is_some_and(|before| *before >= newest) {
            return;
        }
        self.chats.served.insert(user.to_owned(), newest);
        if let Ok(id) = uuid::Uuid::parse_str(user) {
            self.retries.done(RetryKey::Entries(id));
        }
        if user == self.who.user() {
            self.retries.done(RetryKey::HandList);
        }
    }

    /// Entries of an older generation than the server's newest, which it doesn't take.
    pub(super) fn left_behind(&self, action: &Action) -> bool {
        let Action::HandBackEntries { user, head, .. } = action else {
            return false;
        };
        let served = self.chats.served.get(user);
        served.is_some_and(|(generation, _)| head.generation < *generation)
    }

    /// A chat's records wait only for what is handed back about its two people.
    pub(super) fn holds_up(&self, task: &Action, other: &Action) -> bool {
        match (task, other) {
            (Action::HandBackRecords { chat, .. }, Action::HandBackEntries { user, .. }) => {
                user == self.who.user() || self.held_with(chat).as_ref() == Some(user)
            }
            _ => true,
        }
    }

    async fn hand_back_records(&mut self, task: u64, chat: &str, from: u64) -> bool {
        let Ok(id) = uuid::Uuid::parse_str(chat) else {
            self.retries.hold(RetryKey::Task(task));
            return false;
        };
        // Only a listed device may post.
        if self.status() != Some(Status::Listed) || !self.retries.due(RetryKey::HandBack(id)) {
            return false;
        }
        let Some(other) = self.held_with(chat) else {
            return false;
        };
        let held = self.device.as_ref().and_then(|d| d.state.chat(chat));
        let records: Vec<String> = held
            .map_or(&[][..], |chat| &chat.records)
            .iter()
            .skip(usize::try_from(from).unwrap_or(usize::MAX))
            .take(PER_REQUEST)
            .map(|record| record.bytes.clone())
            .collect();
        if records.is_empty() {
            return self.change(Event::Did { id: task }).await;
        }
        self.start_records(chat.to_owned(), other, Some((task, records)));
        false
    }

    /// The accepted list of `user`, as read in this run, that has the entry `head`.
    fn accepted_at(&self, user: &str, head: &Head) -> Option<&List> {
        let state = &self.device.as_ref()?.state;
        self.opening.book.accepted(state, user).find(|list| {
            let number = u32::try_from(head.number).ok();
            u64::from(list.generation()) == head.generation
                && number
                    .and_then(|number| list.hash_at(number))
                    .is_some_and(|hash| base64url(hash.as_bytes()) == head.hash)
        })
    }

    async fn hand_back_entries(&mut self, task: u64, user: &str, head: &Head, from: u64) -> bool {
        let Some(list) = self.accepted_at(user, head) else {
            // Lists read later may have it.
            self.retries.hold(RetryKey::Task(task));
            return false;
        };
        let Some(body) = entries_after(list, from) else {
            return self.change(Event::Did { id: task }).await;
        };
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        let user = user.to_owned();
        let pause = uuid::Uuid::parse_str(&user).map_or(RetryKey::Task(task), RetryKey::Entries);
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_controller_add_entries(&session, user.clone(), body);
            let result = within(CHAT_CALL, call).await.map(drop);
            Answered::Chat(Box::new(Brought::HandedBack {
                pause,
                user,
                result,
            }))
        }));
        false
    }

    fn hand_back_list(&mut self, task: u64, head: &Head) {
        let user = self.who.user().to_owned();
        let body: Option<wire::CreateEeListDto> = self.accepted_at(&user, head).and_then(|list| {
            serde_json::from_value(json!({ "entries": base64url(list.bytes()) })).ok()
        });
        let Some(body) = body else {
            self.retries.hold(RetryKey::Task(task));
            return;
        };
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_controller_create_list(&session, body);
            let result = within(CHAT_CALL, call).await.map(drop);
            let pause = RetryKey::HandList;
            Answered::Chat(Box::new(Brought::HandedBack {
                pause,
                user,
                result,
            }))
        }));
    }

    pub(super) async fn chat_brought(&mut self, brought: Brought) {
        match brought {
            Brought::HandedBack {
                pause,
                user,
                result,
            } => self.handed_back(pause, user, result).await,
            Brought::Records {
                chat,
                other,
                posted,
                records,
                lists,
            } => {
                let Ok(id) = uuid::Uuid::parse_str(&chat) else {
                    return;
                };
                if let Some((task, refused)) = posted {
                    self.posted(id, task, refused).await;
                }
                match records {
                    Some(Ok(records)) => self.take_records(chat, id, other, records, lists).await,
                    Some(Err(error)) => {
                        let newer = self.chats.asked.as_deref() != Some(chat.as_str());
                        // Also after a post that met another record.
                        self.chats.wanted.insert(chat);
                        self.records_unread(id, &error, newer).await;
                    }
                    None => {}
                }
            }
        }
    }

    /// A post is back: the next one of its kind to this chat waits, and a refusal is acted on.
    async fn posted(&mut self, chat: uuid::Uuid, task: u64, refused: Option<E2eeCallError>) {
        let kind = device_todo(&self.device)
            .iter()
            .find(|t| t.id == task)
            .map(|t| matches!(t.action, Action::SignRecord { .. }));
        match kind {
            Some(true) => self.retries.fail(RetryKey::Sign(chat)),
            Some(false) => self.retries.fail(RetryKey::HandBack(chat)),
            None => {}
        }
        let Some(error) = refused else {
            return;
        };
        // The rules know this one by this name.
        if code(&error) == Some("E2EE_SIGNER_UNKNOWN") {
            if self.has_task(task) {
                let why = "signer_unknown".to_owned();
                self.change(Event::Failed { id: task, why }).await;
            }
            return;
        }
        self.refused(task, &error).await;
    }

    /// With `newer` news since the request began, the failure holds nothing back.
    async fn records_unread(&mut self, chat: uuid::Uuid, error: &E2eeCallError, newer: bool) {
        match refusal(error) {
            Refusal::Off => self.off = true,
            Refusal::NotOnDevice => {
                self.forget_registration().await;
                self.retries.fail(RetryKey::Records(chat));
            }
            _ if newer => {}
            Refusal::Retry => self.retries.fail(RetryKey::Records(chat)),
            // Only something new looks again.
            Refusal::Failed(why) => {
                log::warn!("e2ee: a chat's records were refused ({why})");
                self.retries.hold(RetryKey::Records(chat));
            }
        }
    }

    /// The server's records, checked as far as they can be and given to the rules.
    async fn take_records(
        &mut self,
        chat: String,
        id: uuid::Uuid,
        other: String,
        records: wire::DmEncryptionDto,
        lists: Option<Result<Vec<wire::EeDeviceListDto>, E2eeCallError>>,
    ) {
        self.chats.wanted.insert(chat.clone());
        match lists {
            Some(Ok(rows)) => self.listed(None, other.clone(), rows).await,
            Some(Err(error)) if matches!(refusal(&error), Refusal::Retry) => {
                if self.chats.asked.as_deref() == Some(chat.as_str()) {
                    self.retries.fail(RetryKey::Records(id));
                }
                return;
            }
            _ => {}
        }
        // The chat is held with another person by now: this answer was checked for the wrong
        // one, and it is read again.
        if self.held_with(&chat).is_some_and(|held| held != other) {
            self.retries.done(RetryKey::Records(id));
            return;
        }
        let me = self.who.user().to_owned();
        let Some((device, (chat_of, (my_id, other_id)))) = self
            .device
            .as_ref()
            .zip(chat_id(&chat).zip(user_id(&me).zip(user_id(&other))))
        else {
            return;
        };
        // An answer that can't be read is a record that can't be checked.
        let bytes: Vec<Vec<u8>> = records
            .records
            .iter()
            .map(|text| from_base64url(text).map_or_else(Vec::new, |bytes| bytes.to_vec()))
            .collect();
        let bytes: Vec<&[u8]> = bytes.iter().map(Vec::as_slice).collect();
        let book = &self.opening.book;
        let served: Vec<List> = book
            .all(&me)
            .iter()
            .chain(book.all(&other))
            .cloned()
            .collect();
        let (chain, rest) = read_records(&device.state, chat_of, my_id, other_id, &bytes, &served);
        if rest == Some(Rest::Unchecked) && self.chats.again.insert(chat.clone()) {
            // An unknown signer: the lists may have moved on since they were read.
            self.need_sync = true;
            return;
        }
        let accepted = chain.len();
        let event = Event::Records {
            chat: chat.clone(),
            with: other,
            chain,
            rest,
        };
        if !self.change(event).await {
            return;
        }
        if self.chats.asked.as_deref() == Some(chat.as_str()) {
            self.chats.wanted.remove(&chat);
            self.end_lost_turn(&chat).await;
        }
        self.chats.again.remove(&chat);
        self.retries.done(RetryKey::Records(id));
        // Only a log longer than any before ends the pauses: any other can be had at will.
        if accepted > self.chats.longest.get(&chat).copied().unwrap_or(0) {
            self.chats.longest.insert(chat, accepted);
            self.retries.done(RetryKey::Sign(id));
            self.retries.done(RetryKey::HandBack(id));
        }
    }

    async fn handed_back(
        &mut self,
        pause: RetryKey,
        user: String,
        result: Result<(), E2eeCallError>,
    ) {
        match result {
            // The server's list says what is still lacking.
            Err(error) if code(&error) != Some("CONFLICT") => match refusal(&error) {
                Refusal::Off => self.off = true,
                Refusal::Retry => self.retries.fail(pause),
                Refusal::NotOnDevice => {
                    self.forget_registration().await;
                    self.retries.fail(pause);
                }
                Refusal::Failed(why) => {
                    log::warn!("e2ee: a hand back was refused ({why})");
                    self.retries.hold(pause);
                }
            },
            _ => {
                self.retries.fail(pause);
                if user == self.who.user() {
                    self.need_sync = true;
                } else {
                    self.others.insert(user);
                }
            }
        }
    }

    /// Who a tap on a chat is about: as the list of chats has it, read now if it is not here
    /// and can be, or else the person the chat is held with. The rules refuse a tap that names
    /// another than that one.
    async fn tap_person(&mut self, chat: &str) -> Option<String> {
        let listed = self.core.read(|state| state.dm_other(chat));
        if listed.is_some() {
            return listed;
        }
        let backend = self.backend.clone();
        let call = backend.direct_messages_controller_find_user_dm_groups();
        let groups = timeout(LIST_LIMIT, call).await.ok().and_then(Result::ok);
        let listed = groups.and_then(|groups| {
            self.core
                .read(|state| other_in(&groups, chat, state.me_id()))
        });
        listed.or_else(|| self.held_with(chat))
    }

    async fn chat_answer(
        &mut self,
        chat: &str,
        claim: &Claim,
        event: impl FnOnce(String) -> Event,
    ) -> E2eeAnswer {
        if self.device.is_none() {
            return E2eeAnswer::Failed;
        }
        let Some(with) = self.tap_person(chat).await else {
            return E2eeAnswer::Failed;
        };
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        let answer = self.answer_to(event(with)).await;
        // Before the tap is answered: what is sent next is judged by what it did.
        if let Some(device) = &self.device {
            let drawn = gate::drawn(&device.state);
            self.core.set_drawn(self.key.epoch, drawn);
        }
        match answer {
            Some(Answer::None) => E2eeAnswer::Taken,
            Some(Answer::Stale) => E2eeAnswer::Stale,
            Some(Answer::OtherPerson) => E2eeAnswer::OtherPerson,
            _ => E2eeAnswer::Failed,
        }
    }

    fn turning(&self, chat: &str) -> Option<bool> {
        let held = self.device.as_ref()?.state.chat(chat)?;
        held.turning.as_ref().map(|turning| turning.on)
    }

    pub(super) async fn turn_tap(&mut self, chat: String, on: bool, claim: &Claim) -> E2eeAnswer {
        let event = |with| Event::TapTurn {
            chat: chat.clone(),
            with,
            on,
        };
        let answer = self.chat_answer(&chat, claim, event).await;
        if answer == E2eeAnswer::Taken {
            // The person asks: not held back by what was tried before.
            self.end_post_pauses(&chat);
        }
        if answer != E2eeAnswer::Taken || on || self.turning(&chat) == Some(false) {
            return answer;
        }
        // "Turn off" that changed nothing: the chat isn't on, or this device can't sign.
        let mode = self
            .device
            .as_ref()
            .map(|device: &Device| device.state.mode(&chat));
        match mode {
            Some(Mode::Encrypted) => E2eeAnswer::Failed,
            _ => E2eeAnswer::Stale,
        }
    }

    /// Ends whatever pause holds back the record this chat is to get.
    fn end_post_pauses(&mut self, chat: &str) {
        if let Ok(id) = uuid::Uuid::parse_str(chat) {
            self.retries.done(RetryKey::Sign(id));
        }
        let signs = device_todo(&self.device).iter().filter(
            |task| matches!(&task.action, Action::SignRecord { chat: of, .. } if of == chat),
        );
        for task in signs {
            self.retries.done(RetryKey::Task(task.id));
        }
    }

    pub(super) async fn cancel_turn_tap(&mut self, chat: String, claim: &Claim) -> E2eeAnswer {
        if self.turning(&chat).is_none() {
            return E2eeAnswer::Stale;
        }
        let event = |with| Event::TapCancelTurn {
            chat: chat.clone(),
            with,
        };
        self.chat_answer(&chat, claim, event).await
    }

    pub(super) async fn write_readable_tap(
        &mut self,
        chat: String,
        record: Option<RecordPoint>,
        claim: &Claim,
    ) -> E2eeAnswer {
        let record = record.map(|record| Point {
            number: record.number,
            hash: record.hash,
        });
        let event = |with| Event::TapWriteReadable {
            chat: chat.clone(),
            with,
            record,
        };
        self.chat_answer(&chat, claim, event).await
    }
}
