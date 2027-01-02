//! A server with encrypted chats, in memory, for [`FakeBackend`]: one [`Server`] shared by every
//! device of a test, and each device's session in its [`E2eeFakes`]. It reads lists with the
//! real reader, and loses, refuses or holds answers on demand.

mod chat;
/// The server's checks, the fake server's own.
#[path = "../../../semaphore-fake-server/src/chat_rules.rs"]
pub mod chat_rules;

use super::{FakeBackend, decoded};
use async_trait::async_trait;
use semaphore_core::backend::{
    BackendError, BackendResult, E2eeBackend, E2eeCallError, E2eeSession,
};
use semaphore_e2ee::{List, UserId, base64url, from_base64url};
use semaphore_wire::types as wire;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

pub use chat::Chats;

pub const USER: &str = "0a0a0a0a-0000-4000-8000-000000000001";
pub const OTHER_USER: &str = "0b0b0b0b-0000-4000-8000-000000000002";
pub const ADDRESS: &str = "http://server";

/// What happened, in order, on the server and in the stores that share it.
pub type Journal = Arc<Mutex<Vec<String>>>;

#[derive(Default)]
pub struct Rows {
    /// List bytes by user.
    pub lists: HashMap<String, Vec<u8>>,
    /// Devices in order of registration.
    pub devices: Vec<Value>,
    /// Live session ids.
    pub sessions: Vec<String>,
    /// Every register body, as sent.
    pub registered: Vec<Value>,
    /// Every list sent to be created.
    pub created: Vec<String>,
    /// Handover notes by receiving device.
    pub notes: HashMap<String, String>,
    /// Devices that have been on a list: off it, they are `removed`.
    pub was_listed: std::collections::HashSet<String>,
    /// Every body of entries sent to be added.
    pub added: Vec<Value>,
    pub sealed: bool,
    /// What `me` gives for the lists instead, as a server behind would.
    pub stale: Option<Vec<u8>>,
    /// Lists `me` gives before the real one.
    pub also: Vec<Vec<u8>>,
    /// `me` gives entries nothing can read.
    pub garbled: bool,
    /// Sending keys, oldest first.
    pub keys: Vec<FakeKey>,
    /// Every post of seals that was taken: the target and the key refs.
    pub sealed_posts: Vec<(String, Vec<String>)>,
    /// Keys whose chat is gone: a seal of one is answered `unknown`.
    pub gone_chats: std::collections::HashSet<String>,
    /// The most refs one read of keys asked for.
    pub most_read: usize,
    /// A look for missing keys pays no heed to where it should start.
    pub same_page: bool,
    /// A look that starts after a key is answered 400.
    pub forget_before: bool,
    /// Keys a read gives beside those asked for.
    pub unasked: Vec<String>,
    /// Records, messages and the ways to lie about them: `e2ee/chat.rs`.
    pub chats: Chats,
}

/// One sending key: its ref, its header and a seal by device.
#[derive(Clone)]
pub struct FakeKey {
    pub key_ref: String,
    pub header: String,
    pub seals: HashMap<String, String>,
}

pub const PASSWORD: &str = "correct horse";

fn id_of(sign: &semaphore_e2ee::SignKey) -> String {
    uuid::Uuid::from_bytes(*semaphore_e2ee::device_id(sign).as_bytes()).to_string()
}

/// The ids of the active entries of a user's list.
fn active_of(rows: &Rows, user: &str) -> Vec<String> {
    rows.lists.get(user).map_or_else(Vec::new, |bytes| {
        let list = List::read(user_bytes(user), bytes).unwrap();
        list.active().iter().map(|s| id_of(&s.sign)).collect()
    })
}

/// The device rows as the server has them: the status follows the newest list.
fn device_rows(rows: &mut Rows, user: &str) -> Vec<Value> {
    let listed: Vec<String> = rows
        .lists
        .get(user)
        .map(|bytes| {
            let list = List::read(user_bytes(user), bytes).unwrap();
            list.active().iter().map(|s| id_of(&s.sign)).collect()
        })
        .unwrap_or_default();
    rows.was_listed.extend(listed.iter().cloned());
    let mut devices = rows.devices.clone();
    for device in devices.iter_mut().filter(|d| d["userId"] == user) {
        let id = device["id"].as_str().unwrap();
        device["status"] = json!(if listed.iter().any(|l| l == id) {
            "listed"
        } else if rows.was_listed.contains(id) {
            "removed"
        } else {
            "waiting"
        });
    }
    devices.retain(|d| d["userId"] == user);
    devices
}

fn list_row(user: &str, bytes: &[u8]) -> Value {
    let list = List::read(user_bytes(user), bytes).unwrap();
    json!({
        "userId": user,
        "generation": list.generation(),
        "number": list.number(),
        "entries": base64url(bytes),
        "head": base64url(&list.head().to_bytes()),
        "identity": base64url(list.identity().as_bytes()),
    })
}

fn head_of(user: &str, list: &List) -> Value {
    json!({
        "userId": user, "generation": list.generation(), "number": list.number(),
        "head": base64url(&list.head().to_bytes()), "sessionUnknown": [],
    })
}

/// The device a session registered last.
fn device_of(rows: &Rows, sid: &str) -> Option<String> {
    rows.devices
        .iter()
        .rev()
        .find(|d| d["sessionId"] == sid)
        .map(|d| d["id"].as_str().unwrap().to_owned())
}

/// Keeps the list a newer generation replaces.
fn keep_older(rows: &mut Rows, user: &str, new: &List) {
    let Some(have) = rows.lists.get(user) else {
        return;
    };
    let have = List::read(user_bytes(user), have).expect("a good list");
    if have.generation() < new.generation() {
        let row = (user.to_owned(), have.bytes().to_vec());
        rows.chats.older_lists.push(row);
    }
}

pub struct Server {
    /// While true, the public settings can't be read.
    pub settings_down: std::sync::atomic::AtomicBool,
    /// A reading of the settings that starts now is never answered.
    pub settings_hang: AtomicBool,
    pub rows: Mutex<Rows>,
    pub journal: Journal,
    /// `deviceLinkNotes`: a sign-in code passes on the note about a new device's keys.
    pub notes: AtomicBool,
    /// `encryptedDms`; `None` for a server too old to say.
    pub setting: Mutex<Option<bool>>,
    /// How many of an operation's next answers are lost after it was done.
    lose: Mutex<HashMap<&'static str, u32>>,
    /// An operation that fails with this status and code, without being done.
    refuse: Mutex<HashMap<&'static str, (u16, &'static str)>>,
    /// Operations that don't answer until released.
    held: watch::Sender<Vec<&'static str>>,
    /// Operations that are done, but whose answer, as it then was, waits until released.
    answers_held: watch::Sender<Vec<&'static str>>,
    /// Operations held from the call after this many on.
    hold_after: Mutex<HashMap<&'static str, usize>>,
    /// Errors the next calls of an operation get, without being done.
    next: Mutex<HashMap<&'static str, Vec<E2eeCallError>>>,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            settings_down: Default::default(),
            settings_hang: Default::default(),
            rows: Mutex::default(),
            journal: Journal::default(),
            notes: AtomicBool::new(true),
            setting: Mutex::new(Some(true)),
            lose: Mutex::default(),
            refuse: Mutex::default(),
            held: watch::Sender::new(Vec::new()),
            answers_held: watch::Sender::new(Vec::new()),
            hold_after: Mutex::default(),
            next: Mutex::default(),
        }
    }
}

fn failed(status: Option<u16>, code: Option<&str>) -> E2eeCallError {
    E2eeCallError::Failed {
        status,
        code: code.map(str::to_owned),
        retry_after_ms: None,
    }
}

impl Server {
    pub fn lose(&self, op: &'static str, count: u32) {
        self.lose.lock().unwrap().insert(op, count);
    }

    pub fn refuse(&self, op: &'static str, status: u16, code: &'static str) {
        self.refuse.lock().unwrap().insert(op, (status, code));
    }

    /// The next `count` calls of an operation fail so, without being done.
    pub fn fail_next(&self, op: &'static str, count: usize, status: u16, wait_ms: Option<u64>) {
        let code = match status {
            409 => Some("CONFLICT"),
            429 => Some("RATE_LIMITED"),
            404 => Some("NOT_FOUND"),
            _ => Some("BAD_REQUEST"),
        };
        let error = E2eeCallError::Failed {
            status: Some(status),
            code: code.map(str::to_owned),
            retry_after_ms: wait_ms,
        };
        self.next.lock().unwrap().insert(op, vec![error; count]);
    }

    pub fn allow(&self, op: &'static str) {
        self.refuse.lock().unwrap().remove(op);
    }

    pub fn hold(&self, op: &'static str) {
        self.held.send_modify(|held| held.push(op));
    }

    /// From now on `op` is done as it arrives, and answers what was true then once released.
    pub fn hold_answer(&self, op: &'static str) {
        self.answers_held.send_modify(|held| held.push(op));
    }

    /// Lets the next `through` calls of an operation pass, and holds those after them.
    pub fn hold_after(&self, op: &'static str, through: usize) {
        let past = self.count(op) + through;
        self.hold_after.lock().unwrap().insert(op, past);
    }

    /// Returns once `op` is not held.
    pub async fn passes(&self, op: &'static str) {
        let mut held = self.held.subscribe();
        held.wait_for(|held| !held.contains(&op)).await.unwrap();
    }

    pub fn release(&self, op: &'static str) {
        self.hold_after.lock().unwrap().remove(op);
        self.held.send_modify(|held| held.retain(|h| *h != op));
        self.answers_held
            .send_modify(|held| held.retain(|h| *h != op));
    }

    /// How often an operation was asked.
    pub fn count(&self, op: &str) -> usize {
        let line = format!("call {op}");
        self.journal
            .lock()
            .unwrap()
            .iter()
            .filter(|l| **l == line)
            .count()
    }

    pub fn calls(&self) -> usize {
        self.journal
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.starts_with("call "))
            .count()
    }

    pub fn list(&self, user: &str) -> Option<List> {
        let bytes = self.rows.lock().unwrap().lists.get(user)?.clone();
        Some(List::read(user_bytes(user), &bytes).expect("a good list"))
    }

    pub fn put_list(&self, user: &str, list: &List) {
        let mut rows = self.rows.lock().unwrap();
        keep_older(&mut rows, user, list);
        rows.lists.insert(user.to_owned(), list.bytes().to_vec());
    }

    /// A request in the journal, with what it carried.
    pub(crate) fn note(&self, op: &str, carried: &str) {
        let line = format!("sent {op} {carried}");
        self.journal.lock().unwrap().push(line);
    }

    /// A request as it arrives: in the journal, then held, refused or failed as told.
    async fn arrive(&self, op: &'static str, carried: String) -> Result<(), E2eeCallError> {
        self.journal.lock().unwrap().push(format!("call {op}"));
        super::journal::record(&format!("e2ee {op}"), &[], None);
        self.note(op, &carried);
        let past = self.hold_after.lock().unwrap().get(op).copied();
        if past.is_some_and(|past| self.count(op) > past) {
            self.hold(op);
        }
        let mut held = self.held.subscribe();
        held.wait_for(|held| !held.contains(&op)).await.unwrap();
        if let Some((status, code)) = self.refuse.lock().unwrap().get(op) {
            return Err(failed(Some(*status), Some(code)));
        }
        if let Some(error) = self.next.lock().unwrap().get_mut(op).and_then(Vec::pop) {
            return Err(error);
        }
        Ok(())
    }

    /// Whether the answer to a request that was done is lost.
    fn lost(&self, op: &'static str) -> bool {
        let mut lose = self.lose.lock().unwrap();
        match lose.get_mut(op) {
            Some(left) if *left > 0 => {
                *left -= 1;
                true
            }
            _ => false,
        }
    }

    async fn ask<T>(
        &self,
        op: &'static str,
        session: &E2eeSession,
        carried: String,
        work: impl FnOnce(&mut Rows) -> Result<T, E2eeCallError>,
    ) -> Result<T, E2eeCallError> {
        self.arrive(op, carried).await?;
        let answer = {
            let mut rows = self.rows.lock().unwrap();
            if !rows.sessions.contains(&session.session) {
                return Err(failed(Some(401), None));
            }
            work(&mut rows)
        };
        let mut held = self.answers_held.subscribe();
        held.wait_for(|held| !held.contains(&op)).await.unwrap();
        if self.lost(op) {
            return Err(failed(None, None));
        }
        answer
    }
}

pub fn user_bytes(user: &str) -> UserId {
    UserId::new(uuid::Uuid::parse_str(user).unwrap().into_bytes())
}

/// One device's way to the server.
#[derive(Default)]
pub struct E2eeFakes {
    /// Added entries are refused before they are sent.
    pub unsent_entries: std::sync::atomic::AtomicBool,
    pub server: Mutex<Option<Arc<Server>>>,
    pub session: Mutex<Option<E2eeSession>>,
    /// Run once, the next time the session is asked for.
    pub on_session_read: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl E2eeFakes {
    pub fn settings_hang(&self) -> bool {
        let server = self.server.lock().unwrap();
        server
            .as_ref()
            .is_some_and(|server| server.settings_hang.load(Ordering::SeqCst))
    }

    pub fn settings(&self) -> Option<BackendResult<wire::PublicSettingsResponseDto>> {
        let server = self.server.lock().unwrap().clone()?;
        if server.settings_down.load(Ordering::SeqCst) {
            return Some(Err(super::refused()));
        }
        server.journal.lock().unwrap().push("read settings".into());
        let mut settings = json!({
            "name": "Test", "registrationMode": "OPEN", "maxFileSizeBytes": 1000,
            "gifSearchEnabled": false, "appBrowserLogin": false,
            "attachmentTypeCaps": { "imageBytes": 1, "videoBytes": 1, "audioBytes": 1, "documentBytes": 1 },
            "maxMessageLength": 4000, "passwordResetEnabled": true, "desktopBrowserLogin": false,
            "deviceLinkSignIn": true, "apiLevel": 1,
        });
        settings["deviceLinkNotes"] = json!(server.notes.load(Ordering::SeqCst));
        if let Some(on) = *server.setting.lock().unwrap() {
            settings["encryptedDms"] = json!(on);
        }
        Some(decoded(settings))
    }

    fn server(&self) -> Result<Arc<Server>, E2eeCallError> {
        self.server
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| failed(None, None))
    }

    /// A readable edit of a message the server has, checked as it checks one; `None` for any
    /// other message.
    pub fn readable_edit(
        &self,
        id: &str,
        body: &wire::UpdateMessageDto,
    ) -> Option<BackendResult<wire::MessageDto>> {
        let server = self.server.lock().unwrap().clone()?;
        let body = serde_json::to_value(body).unwrap();
        let carried = format!("{} {id} {body}", chat::form(&body));
        server.note("update_message", &carried);
        // Its own statement, so the rows are free again before the edit takes them.
        let known = server
            .rows
            .lock()
            .unwrap()
            .chats
            .messages
            .iter()
            .any(|m| m.id == id);
        if !known {
            return None;
        }
        let session = self.session.lock().unwrap().clone();
        let user = session.map_or_else(|| USER.to_owned(), |s| s.user);
        Some(
            server
                .edit_readable(&user, id, &body)
                .map_err(backend_error),
        )
    }

    /// Put a request of the ordinary backend in the server's journal.
    pub fn sent(&self, op: &str, carried: String) {
        if let Some(server) = self.server.lock().unwrap().clone() {
            server.note(op, &carried);
        }
    }

    /// Whether the server takes a file on a message.
    pub fn takes_file(&self, id: &str) -> BackendResult<()> {
        match self.server.lock().unwrap().clone() {
            Some(server) => server.takes_file(id).map_err(backend_error),
            None => Ok(()),
        }
    }

    /// Whether the server takes a reaction on a message.
    pub fn takes_content(&self, id: &str) -> BackendResult<()> {
        match self.server.lock().unwrap().clone() {
            Some(server) => server.takes_content(id).map_err(backend_error),
            None => Ok(()),
        }
    }

    /// The server, if `session` is still this device's.
    fn check(&self, session: &E2eeSession) -> Result<Arc<Server>, E2eeCallError> {
        if self.session.lock().unwrap().as_ref() != Some(session) {
            return Err(E2eeCallError::NotSent);
        }
        self.server()
    }
}

fn backend_error(refused: chat_rules::Refused) -> BackendError {
    super::api_error(refused.status, parsed(json!(refused.code)), refused.message)
}

fn parsed<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("the fake matches the contract")
}

#[async_trait]
impl E2eeBackend for FakeBackend {
    fn e2ee_address(&self) -> Option<String> {
        let server = self.e2ee.server.lock().unwrap();
        server.is_some().then(|| ADDRESS.to_owned())
    }

    fn e2ee_session(&self) -> Option<E2eeSession> {
        let hook = self.e2ee.on_session_read.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        self.e2ee.session.lock().unwrap().clone()
    }

    async fn e2ee_controller_get_me(
        &self,
        session: &E2eeSession,
    ) -> Result<wire::EeMeResponseDto, E2eeCallError> {
        let user = session.user.clone();
        let server = self.e2ee.check(session)?;
        let answer = server
            .ask("me", session, String::new(), |rows| {
                let devices = device_rows(rows, &user);
                let stale = rows.stale.as_ref();
                let stale = stale.filter(|_| !rows.chats.lies.lists.contains_key(&user));
                let own = match stale {
                    Some(stale) => vec![stale],
                    None => chat::served_lists(rows, &user),
                };
                let mut lists: Vec<Value> = rows
                    .also
                    .iter()
                    .chain(own)
                    .map(|bytes| list_row(&user, bytes))
                    .collect();
                if rows.garbled {
                    for list in &mut lists {
                        list["entries"] = json!("AAAA");
                    }
                }
                Ok(parsed(json!({
                    "lists": lists, "devices": devices, "now": 1000, "sealed": rows.sealed,
                })))
            })
            .await;
        self.e2ee
            .check(session)
            .map_err(|_| E2eeCallError::SessionChanged)?;
        answer
    }

    async fn e2ee_controller_register_device(
        &self,
        session: &E2eeSession,
        body: wire::RegisterEeDeviceDto,
    ) -> Result<wire::EeDeviceDto, E2eeCallError> {
        let body = serde_json::to_value(body).unwrap();
        let sid = session.session.clone();
        let user = session.user.clone();
        self.e2ee
            .check(session)?
            .ask("register", session, body.to_string(), |rows| {
                rows.registered.push(body.clone());
                let listed = rows.lists.get(&user).map(|bytes| {
                    let list = List::read(user_bytes(&user), bytes).unwrap();
                    list.active().iter().any(|subject| {
                        base64url(subject.sign.as_bytes()) == body["signKey"].as_str().unwrap()
                    })
                });
                if listed == Some(false) && body.get("consent").is_none() {
                    return Err(failed(Some(400), Some("BAD_REQUEST")));
                }
                let sign = from_base64url(body["signKey"].as_str().unwrap()).unwrap();
                let sign = semaphore_e2ee::SignKey::new(sign[..].try_into().unwrap()).unwrap();
                let id = uuid::Uuid::from_bytes(*semaphore_e2ee::device_id(&sign).as_bytes())
                    .to_string();
                let row = json!({
                    "id": id, "userId": user, "role": 1,
                    "signKey": body["signKey"], "sealKey": body["sealKey"],
                    "consent": body.get("consent"),
                    "status": if listed == Some(true) { "listed" } else { "waiting" },
                    "sessionId": sid, "lastUsedAt": null,
                });
                // A session stands on one device row.
                rows.devices.retain(|device| {
                    device["id"] != id.as_str()
                        && (device["sessionId"] != sid.as_str()
                            || rows.was_listed.contains(device["id"].as_str().unwrap()))
                });
                for device in &mut rows.devices {
                    if device["sessionId"] == sid.as_str() && device["id"] != id.as_str() {
                        device["sessionId"] = Value::Null;
                    }
                }
                rows.devices.push(row.clone());
                Ok(parsed(row))
            })
            .await
    }

    async fn e2ee_controller_create_list(
        &self,
        session: &E2eeSession,
        body: wire::CreateEeListDto,
    ) -> Result<wire::EeListHeadDto, E2eeCallError> {
        let user = session.user.clone();
        let sid = session.session.clone();
        let body = serde_json::to_value(body).unwrap();
        let entries = body["entries"].as_str().unwrap().to_owned();
        let password = body["password"].as_str().map(str::to_owned);
        self.e2ee
            .check(session)?
            .ask("create_list", session, body.to_string(), |rows| {
                rows.created.push(entries.clone());
                let bytes = from_base64url(&entries).unwrap().to_vec();
                let list = List::read(user_bytes(&user), &bytes)
                    .map_err(|_| failed(Some(400), Some("BAD_REQUEST")))?;
                if let Some(have) = rows.lists.get(&user).filter(|have| **have != bytes) {
                    let have = List::read(user_bytes(&user), have).unwrap();
                    if list.generation() <= have.generation() {
                        return Err(failed(Some(409), Some("CONFLICT")));
                    }
                    if password.as_deref() != Some(PASSWORD) {
                        return Err(failed(Some(403), Some("FORBIDDEN")));
                    }
                    // Starting over ends every other session.
                    rows.sessions.retain(|id| *id == sid);
                }
                keep_older(rows, &user, &list);
                rows.lists.insert(user.clone(), bytes);
                Ok(parsed(head_of(&user, &list)))
            })
            .await
    }

    async fn e2ee_controller_add_entries(
        &self,
        session: &E2eeSession,
        user_id: String,
        body: wire::AddEeListEntriesDto,
    ) -> Result<wire::EeListHeadDto, E2eeCallError> {
        let body = serde_json::to_value(body).unwrap();
        let unsent = &self.e2ee.unsent_entries;
        if unsent.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(E2eeCallError::NotSent);
        }
        let (to, of) = (self.e2ee.check(session)?, session.clone());
        let sent = async move {
            let carried = format!("{user_id} {body}");
            to.ask("add_entries", &of, carried, move |rows| {
                rows.added.push(body.clone());
                let conflict = || failed(Some(409), Some("CONFLICT"));
                let have = rows.lists.get(&user_id).ok_or_else(conflict)?.clone();
                let list = List::read(user_bytes(&user_id), &have).unwrap();
                let entries: Vec<Vec<u8>> = body["entries"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| from_base64url(e.as_str().unwrap()).unwrap().to_vec())
                    .collect();
                let from = body["from"].as_u64().unwrap();
                if body["generation"] != u64::from(list.generation()) {
                    return Err(conflict());
                }
                // Sent again after it was taken.
                let stored = u64::from(list.number());
                if from <= stored {
                    let same = entries.iter().enumerate().all(|(at, bytes)| {
                        list.entry(from as u32 + at as u32) == Some(bytes.as_slice())
                    });
                    return if same {
                        Ok(parsed(head_of(&user_id, &list)))
                    } else {
                        Err(conflict())
                    };
                }
                if from != stored + 1 {
                    return Err(conflict());
                }
                device_rows(rows, &user_id);
                let mut whole = have;
                entries.iter().for_each(|e| whole.extend_from_slice(e));
                let list = List::read(user_bytes(&user_id), &whole)
                    .map_err(|_| failed(Some(400), Some("BAD_REQUEST")))?;
                rows.lists.insert(user_id.clone(), whole);
                // A device taken off the list has its session ended.
                let ended: Vec<Value> = device_rows(rows, &user_id)
                    .into_iter()
                    .filter(|device| device["status"] == "removed")
                    .map(|device| device["sessionId"].clone())
                    .collect();
                rows.sessions
                    .retain(|sid| !ended.iter().any(|gone| *gone == sid.as_str()));
                Ok(parsed(head_of(&user_id, &list)))
            })
            .await
        };
        // What was sent gets there, also if nobody waits for the answer.
        let answer = tokio::spawn(sent).await.unwrap();
        self.e2ee
            .check(session)
            .map_err(|_| E2eeCallError::SessionChanged)?;
        answer
    }

    async fn e2ee_controller_get_lists(
        &self,
        session: &E2eeSession,
        user_ids: Option<Vec<uuid::Uuid>>,
    ) -> Result<Vec<wire::EeDeviceListDto>, E2eeCallError> {
        let server = self.e2ee.check(session)?;
        // Lists that take turns come after a round trip, so that a loop moves the clock.
        if !server.rows.lock().unwrap().chats.lies.turns.is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        server
            .ask("lists", session, format!("{user_ids:?}"), |rows| {
                for id in user_ids.iter().flatten() {
                    let id = id.to_string();
                    if let Some(turns) = rows.chats.lies.turns.get_mut(&id) {
                        turns.rotate_left(1);
                        let now = turns.last().cloned().expect("a list to show");
                        rows.chats.lies.lists.insert(id, now);
                    }
                }
                Ok(user_ids
                    .unwrap_or_default()
                    .iter()
                    .flat_map(|id| {
                        let id = id.to_string();
                        chat::served_lists(rows, &id)
                            .into_iter()
                            .map(move |bytes| parsed(list_row(&id, bytes)))
                    })
                    .collect())
            })
            .await
    }

    async fn e2ee_keys_controller_put_handover(
        &self,
        session: &E2eeSession,
        device_id: String,
        body: wire::PutEeHandoverDto,
    ) -> Result<wire::EeHandoverDto, E2eeCallError> {
        let note = serde_json::to_value(body).unwrap()["note"]
            .as_str()
            .unwrap()
            .to_owned();
        self.e2ee
            .check(session)?
            .ask("put_note", session, format!("{device_id} {note}"), |rows| {
                if rows.notes.get(&device_id).is_some_and(|have| *have != note) {
                    return Err(failed(Some(409), Some("CONFLICT")));
                }
                rows.notes.insert(device_id.clone(), note.clone());
                Ok(parsed(json!({
                    "createdAt": "2026-01-01T00:00:00Z", "deviceId": device_id, "note": note,
                })))
            })
            .await
    }

    async fn e2ee_keys_controller_get_handover(
        &self,
        session: &E2eeSession,
        device_id: String,
    ) -> Result<wire::EeHandoverDto, E2eeCallError> {
        let sid = session.session.clone();
        self.e2ee
            .check(session)?
            .ask("get_note", session, device_id.clone(), |rows| {
                if device_of(rows, &sid).as_deref() != Some(device_id.as_str()) {
                    return Err(failed(Some(403), Some("FORBIDDEN")));
                }
                let note = rows
                    .notes
                    .get(&device_id)
                    .ok_or_else(|| failed(Some(404), Some("NOT_FOUND")))?;
                Ok(parsed(json!({
                    "createdAt": "2026-01-01T00:00:00Z", "deviceId": device_id, "note": note,
                })))
            })
            .await
    }

    async fn e2ee_missing_keys(
        &self,
        session: &E2eeSession,
        device: String,
        before: Option<String>,
        limit: Option<std::num::NonZeroU64>,
    ) -> Result<Vec<wire::EeKeyHeaderDto>, E2eeCallError> {
        let user = session.user.clone();
        self.e2ee
            .check(session)?
            .ask("missing", session, format!("{device} {before:?}"), |rows| {
                let bad = || failed(Some(400), Some("BAD_REQUEST"));
                let active = active_of(rows, &user);
                if !active.contains(&device) {
                    return Err(bad());
                }
                if rows.forget_before && before.is_some() {
                    return Err(bad());
                }
                let end = match before.as_ref().filter(|_| !rows.same_page) {
                    None => rows.keys.len(),
                    Some(before) => rows
                        .keys
                        .iter()
                        .position(|key| key.key_ref == *before)
                        .ok_or_else(bad)?,
                };
                let limit = limit.map_or(300, |limit| limit.get() as usize);
                Ok(rows.keys[..end]
                    .iter()
                    .rev()
                    .filter(|key| !key.seals.contains_key(&device))
                    .filter(|key| active.iter().any(|id| key.seals.contains_key(id)))
                    .take(limit)
                    .map(|key| {
                        let swapped = rows.chats.lies.headers.get(&key.key_ref);
                        let header = swapped.unwrap_or(&key.header);
                        parsed(json!({ "ref": key.key_ref, "header": header }))
                    })
                    .collect())
            })
            .await
    }

    async fn e2ee_keys(
        &self,
        session: &E2eeSession,
        refs: Vec<String>,
    ) -> Result<Vec<wire::EeKeyDto>, E2eeCallError> {
        let user = session.user.clone();
        self.e2ee
            .check(session)?
            .ask("keys", session, refs.join(" "), |rows| {
                rows.most_read = rows.most_read.max(refs.len());
                let by_ref: HashMap<&str, &FakeKey> = rows
                    .keys
                    .iter()
                    .map(|key| (key.key_ref.as_str(), key))
                    .collect();
                Ok(refs
                    .iter()
                    .chain(&rows.unasked)
                    .filter_map(|key_ref| by_ref.get(key_ref.as_str()))
                    .map(|key| {
                        let swapped = rows.chats.lies.headers.get(&key.key_ref);
                        parsed(json!({
                            "ref": key.key_ref,
                            "header": swapped.unwrap_or(&key.header),
                            "seals": chat::own_seals(rows, &user, key),
                        }))
                    })
                    .collect())
            })
            .await
    }

    async fn e2ee_post_seals(
        &self,
        session: &E2eeSession,
        device: String,
        seals: Vec<wire::EeKeyRefSealDto>,
    ) -> Result<Vec<wire::EeKeySealResultDto>, E2eeCallError> {
        let user = session.user.clone();
        let posted: Vec<Value> = seals
            .iter()
            .map(|seal| json!({ "ref": seal.key_ref, "sealed": seal.sealed.to_string() }))
            .collect();
        let carried = format!("{device} {}", json!(posted));
        self.e2ee
            .check(session)?
            .ask("seals", session, carried, |rows| {
                if !active_of(rows, &user).contains(&device) {
                    return Err(failed(Some(400), Some("BAD_REQUEST")));
                }
                let refs = seals.iter().map(|seal| seal.key_ref.clone()).collect();
                rows.sealed_posts.push((device.clone(), refs));
                let mut by_ref: HashMap<String, &mut FakeKey> = HashMap::new();
                for key in &mut rows.keys {
                    by_ref.insert(key.key_ref.clone(), key);
                }
                Ok(seals
                    .iter()
                    .map(|seal| {
                        let found = by_ref.get_mut(seal.key_ref.as_str());
                        let status = match found {
                            Some(key) if !rows.gone_chats.contains(&seal.key_ref) => {
                                if key.seals.contains_key(&device) {
                                    "present"
                                } else {
                                    key.seals.insert(device.clone(), seal.sealed.to_string());
                                    rows.chats.owners.insert(device.clone(), user.clone());
                                    "stored"
                                }
                            }
                            _ => "unknown",
                        };
                        parsed(json!({ "ref": seal.key_ref, "status": status }))
                    })
                    .collect())
            })
            .await
    }

    async fn e2ee_records(
        &self,
        session: &E2eeSession,
        chat: String,
    ) -> Result<wire::DmEncryptionDto, E2eeCallError> {
        self.e2ee.check(session)?.records(session, chat).await
    }

    async fn e2ee_post_records(
        &self,
        session: &E2eeSession,
        chat: String,
        records: Vec<String>,
    ) -> Result<wire::DmEncryptionDto, E2eeCallError> {
        let server = self.e2ee.check(session)?;
        server.take_records(session, chat, records).await
    }

    async fn e2ee_post_key(
        &self,
        session: &E2eeSession,
        body: wire::PostEeKeyDto,
    ) -> Result<wire::EeKeyStoredDto, E2eeCallError> {
        self.e2ee.check(session)?.take_key(session, body).await
    }

    async fn e2ee_delete_seal(
        &self,
        session: &E2eeSession,
        key_ref: String,
        device: String,
    ) -> Result<(), E2eeCallError> {
        let server = self.e2ee.check(session)?;
        server.drop_seal(session, key_ref, device).await
    }

    async fn e2ee_post_message(
        &self,
        session: &E2eeSession,
        body: wire::CreateMessageDto,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        self.e2ee.check(session)?.take_message(session, body).await
    }

    async fn e2ee_edit_message(
        &self,
        session: &E2eeSession,
        id: String,
        body: wire::UpdateMessageDto,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        let server = self.e2ee.check(session)?;
        server.take_edit(session, id, body).await
    }

    async fn e2ee_message(
        &self,
        session: &E2eeSession,
        id: String,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        self.e2ee.check(session)?.one_message(session, id).await
    }

    async fn e2ee_sessions(
        &self,
        session: &E2eeSession,
    ) -> Result<Vec<wire::SessionInfoDto>, E2eeCallError> {
        let own = session.session.clone();
        self.e2ee
            .check(session)?
            .ask("sessions", session, String::new(), |rows| {
                Ok(rows
                    .sessions
                    .iter()
                    .map(|id| {
                        parsed(json!({
                            "id": id, "deviceName": format!("Device {id}"),
                            "createdAt": "2026-01-01T00:00:00Z",
                            "expiresAt": "2027-01-01T00:00:00Z",
                            "lastUsedAt": "2026-01-01T00:00:00Z",
                            "ipAddress": null, "isCurrent": *id == own,
                        }))
                    })
                    .collect())
            })
            .await
    }

    async fn e2ee_end_session(
        &self,
        session: &E2eeSession,
        session_id: String,
    ) -> Result<wire::RevokeSessionResponseDto, E2eeCallError> {
        self.e2ee
            .check(session)?
            .ask("end_session", session, session_id.clone(), |rows| {
                rows.sessions.retain(|id| *id != session_id);
                Ok(parsed(json!({ "message": "ok" })))
            })
            .await
    }
}
