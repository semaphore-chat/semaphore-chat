//! The chats of [`Server`]: records, new sending keys, sealed and readable messages, checked as
//! the real server checks them (`chat_rules`, the fake server's own), and the ways a server can
//! misbehave ([`Lies`]).
//!
//! What it stores goes to the journal: `stored record <chat> <number> on|off`,
//! `stored key <ref>`, `deleted seal <ref> <device>`, `stored readable <chat> <id>`,
//! `stored sealed <chat> <id>`.

use super::chat_rules::{self as rules, Refused};
use super::{FakeKey, OTHER_USER, Rows, Server, USER, device_of, id_of, parsed, user_bytes};
use semaphore_core::backend::E2eeCallError;
use semaphore_e2ee::{Header, List, Role, base64url, from_base64url};
use semaphore_wire::types as wire;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const DAY: i64 = 24 * 60 * 60;
const TIME: &str = "2026-01-01T00:00:00Z";

/// What a server that misbehaves does instead. Lost, refused and late answers are
/// [`Server::lose`], [`Server::refuse`] and [`Server::hold`].
#[derive(Default)]
pub struct Lies {
    /// Only this many records of a chat are answered: 0 hides them, fewer than all cuts them.
    pub records_shown: HashMap<String, usize>,
    /// What `me` and `lists` give for a user instead: an older list, or a forked one.
    pub lists: HashMap<String, Vec<u8>>,
    /// The header (base64url) answered for a key ref instead of its own.
    pub headers: HashMap<String, String>,
    /// Sealed messages are answered without their bytes: only the stand-in is left.
    pub strip_sealed: bool,
    /// Readable messages and edits are taken in an encrypted chat.
    pub takes_readable: bool,
}

/// What the server holds of chats.
#[derive(Default)]
pub struct Chats {
    /// Members and whether it is a group. A chat not named here is [`USER`] and [`OTHER_USER`]'s.
    pub dms: HashMap<String, (Vec<String>, bool)>,
    pub logs: HashMap<String, rules::Chat>,
    /// Every message, oldest first, as the server has it.
    pub messages: Vec<wire::MessageDto>,
    /// The people of a blocked chat can't write records, keys or messages.
    pub blocked: HashSet<String>,
    /// Users none of whose devices was used within the last 14 days.
    pub idle: HashSet<String>,
    /// Lists of earlier generations.
    pub older_lists: Vec<(String, Vec<u8>)>,
    /// When each posted key was stored.
    key_times: HashMap<String, i64>,
    /// The server's time in seconds; `me` says the same.
    pub now: i64,
    pub lies: Lies,
}

pub(super) fn call_error(refused: &Refused) -> E2eeCallError {
    E2eeCallError::Failed {
        status: Some(refused.status),
        code: Some(refused.code.to_owned()),
        retry_after_ms: None,
    }
}

fn members(rows: &Rows, chat: &str) -> (Vec<String>, bool) {
    rows.chats.dms.get(chat).cloned().unwrap_or_else(|| {
        let mut both = vec![USER.to_owned(), OTHER_USER.to_owned()];
        both.sort();
        (both, false)
    })
}

/// Every list of a user, oldest generation first.
fn lists_of(rows: &Rows, user: &str) -> Vec<List> {
    let older = rows.chats.older_lists.iter().filter(|(u, _)| u == user);
    let mut lists: Vec<List> = older
        .map(|(_, bytes)| bytes)
        .chain(rows.lists.get(user))
        .filter_map(|bytes| List::read(user_bytes(user), bytes).ok())
        .collect();
    lists.sort_by_key(List::generation);
    lists
}

fn people(rows: &Rows, ids: &[String]) -> Vec<rules::Person> {
    ids.iter()
        .map(|id| {
            let lists = lists_of(rows, id);
            let listed_app = lists
                .last()
                .is_some_and(|list| list.active().iter().any(|s| s.role == Role::App));
            rules::Person {
                id: id.clone(),
                lists,
                listed_app,
                used_lately: !rows.chats.idle.contains(id),
            }
        })
        .collect()
}

/// The device the session registered last, and whether it is a listed app of the user.
fn session_row(rows: &Rows, user: &str, sid: &str) -> Option<(String, bool)> {
    let device = device_of(rows, sid)?;
    let listed = lists_of(rows, user).last().is_some_and(|list| {
        list.active()
            .iter()
            .any(|s| s.role == Role::App && id_of(&s.sign) == device)
    });
    Some((device, listed))
}

fn session_device(rows: &Rows, user: &str, sid: &str) -> Option<String> {
    session_row(rows, user, sid).and_then(|(device, listed)| listed.then_some(device))
}

/// Whose list names a device.
fn owner(rows: &Rows, device: &str) -> Option<String> {
    let older = rows.chats.older_lists.iter().map(|(u, b)| (u, b));
    older.chain(&rows.lists).find_map(|(user, bytes)| {
        let list = List::read(user_bytes(user), bytes).ok()?;
        let named = list.active().iter().any(|s| id_of(&s.sign) == device);
        named.then(|| user.clone())
    })
}

/// A stored key as the checks take it: what its header says, and who its seals are for.
fn key_of(rows: &Rows, key_ref: &str) -> Option<rules::Key> {
    let key = rows.keys.iter().find(|k| k.key_ref == key_ref)?;
    let header = from_base64url(&key.header)?.to_vec();
    let outer = Header::read_outer(&header).ok()?;
    let text = |bytes: &[u8; 16]| uuid::Uuid::from_bytes(*bytes).to_string();
    Some(rules::Key {
        key_ref: key.key_ref.clone(),
        dm: text(outer.chat().as_bytes()),
        user: text(outer.user().as_bytes()),
        device: text(outer.device().as_bytes()),
        header,
        seals: key
            .seals
            .iter()
            .map(|(device, sealed)| {
                let user = owner(rows, device).unwrap_or_default();
                let sealed = from_base64url(sealed).map_or_else(Vec::new, |s| s.to_vec());
                (user, device.clone(), sealed)
            })
            .collect(),
        made: rows.chats.key_times.get(key_ref).copied().unwrap_or(0),
    })
}

/// The seals of a key that `user` may read, by device.
pub(super) fn own_seals(rows: &Rows, user: &str, key: &FakeKey) -> Vec<Value> {
    key.seals
        .iter()
        .filter(|(device, _)| owner(rows, device).is_none_or(|owner| owner == user))
        .map(|(device, sealed)| json!({ "device": device, "sealed": sealed }))
        .collect()
}

/// The `me` and `lists` answer for a user, if the server lies about it.
pub(super) fn served_list<'a>(rows: &'a Rows, user: &str) -> Option<&'a Vec<u8>> {
    rows.chats.lies.lists.get(user)
}

fn records_dto(rows: &Rows, chat: &str) -> wire::DmEncryptionDto {
    let shown = rows.chats.lies.records_shown.get(chat).copied();
    let log = rows.chats.logs.get(chat).cloned().unwrap_or_default();
    let (records, times) = log.dto(shown.unwrap_or(usize::MAX));
    parsed(json!({ "records": records, "times": times }))
}

/// A message as the server answers it.
fn shown(rows: &Rows, mut message: wire::MessageDto) -> wire::MessageDto {
    if rows.chats.lies.strip_sealed {
        message.sealed = None;
        message.revision = None;
    }
    message
}

/// A new stored message: readable `spans`, or `sealed` with the stand-in as its one span.
fn message(
    chat: &str,
    author: &str,
    id: &str,
    nonce: Option<&str>,
    spans: Value,
    sealed: Option<&[u8]>,
    reply_to: Option<&str>,
) -> wire::MessageDto {
    let spans = match sealed {
        Some(_) => json!([{ "type": "PLAINTEXT", "text": rules::STAND_IN }]),
        None => spans,
    };
    let mut value = json!({
        "id": id, "authorId": author, "channelId": null, "directMessageGroupId": chat,
        "clientNonce": nonce, "spans": spans, "attachments": [], "reactions": [],
        "sealedReactions": [], "sentAt": TIME, "editedAt": null, "deletedAt": null,
        "parentMessageId": null, "pendingAttachments": 0, "pinned": false, "pinnedAt": null,
        "pinnedBy": null, "replyCount": 0, "lastReplyAt": null, "replyToId": reply_to,
    });
    if let Some(bytes) = sealed {
        value["sealed"] = json!(base64url(bytes));
        value["revision"] = json!(0);
    }
    parsed(value)
}

/// A send: a retry gets the message the first one made.
fn post(
    rows: &mut Rows,
    journal: &mut Vec<String>,
    user: &str,
    sid: Option<&str>,
    body: &Value,
) -> Result<wire::MessageDto, Refused> {
    let chat = body["directMessageGroupId"].as_str().unwrap_or_default();
    let (ids, _) = members(rows, chat);
    if !ids.iter().any(|id| id == user) {
        return Err(rules::refused(403, "FORBIDDEN", "not a member"));
    }
    let bytes = body["sealed"]
        .as_str()
        .map(|sealed| from_base64url(sealed).map_or_else(Vec::new, |b| b.to_vec()));
    let sealed_id = bytes.as_deref().map(rules::sealed_id).transpose()?;
    let nonce = sealed_id.as_deref().or(body["clientNonce"].as_str());
    let sent = rows.chats.messages.iter().find(|m| {
        m.author_id.as_deref() == Some(user)
            && m.client_nonce.is_some()
            && m.client_nonce.as_deref() == nonce
    });
    if let Some(sent) = sent {
        return if sent.direct_message_group_id.as_deref() == Some(chat) {
            Ok(sent.clone())
        } else {
            Err(rules::refused(409, "NONCE_CONFLICT", "used elsewhere"))
        };
    }
    if rows.chats.blocked.contains(chat) {
        return Err(rules::DM_BLOCKED);
    }
    let log = rows.chats.logs.get(chat).cloned().unwrap_or_default();
    let reply_to = body["replyToId"].as_str();
    let stored = match (&bytes, &sealed_id) {
        (Some(bytes), Some(id)) => {
            if rows.chats.messages.iter().any(|m| m.id == *id) {
                return Err(rules::ID_TAKEN);
            }
            let people = people(rows, &ids);
            let key = key_of(rows, &rules::sealed_key_ref(bytes));
            let device = sid.and_then(|sid| session_device(rows, user, sid));
            let sealed = rules::Sealed {
                dm: chat,
                author: user,
                people: &people,
                bytes,
                key: key.as_ref(),
                session_device: device.as_deref(),
            };
            rules::post_sealed(&log, id, &sealed)?;
            journal.push(format!("stored sealed {chat} {id}"));
            message(chat, user, id, Some(id), Value::Null, Some(bytes), reply_to)
        }
        _ => {
            if log.encrypted() && !rows.chats.lies.takes_readable {
                return Err(rules::CHAT_ENCRYPTED);
            }
            let id = uuid::Uuid::from_u128(0x5e_0000 + rows.chats.messages.len() as u128);
            let id = id.to_string();
            journal.push(format!("stored readable {chat} {id}"));
            let spans = body["spans"].clone();
            message(chat, user, &id, nonce, spans, None, reply_to)
        }
    };
    rows.chats.messages.push(stored.clone());
    Ok(stored)
}

/// An edit, sealed or readable, each only of its own form.
fn edit(
    rows: &mut Rows,
    journal: &mut Vec<String>,
    user: &str,
    sid: Option<&str>,
    id: &str,
    body: &Value,
) -> Result<wire::MessageDto, Refused> {
    let not_found = rules::refused(404, "NOT_FOUND", "Message not found");
    let at = rows.chats.messages.iter().position(|m| m.id == id);
    let at = at.ok_or(not_found)?;
    let stored = rows.chats.messages[at].clone();
    let chat = stored.direct_message_group_id.clone().unwrap_or_default();
    if stored.author_id.as_deref() != Some(user) {
        return Err(rules::refused(403, "FORBIDDEN", "not the author"));
    }
    let log = rows.chats.logs.get(&chat).cloned().unwrap_or_default();
    let Some(sealed) = body["sealed"].as_str() else {
        match rules::edit_readable(&log, stored.sealed.is_some()) {
            Err(refused) if stored.sealed.is_some() || !rows.chats.lies.takes_readable => {
                return Err(refused);
            }
            _ => {}
        }
        let message = &mut rows.chats.messages[at];
        message.spans = parsed(body["spans"].clone());
        message.edited_at = Some(parsed(json!(TIME)));
        journal.push(format!("stored readable {chat} {id}"));
        return Ok(message.clone());
    };
    let Some(old) = stored.sealed.as_deref() else {
        return Err(rules::MESSAGE_NOT_ENCRYPTED);
    };
    let old = from_base64url(old).map_or_else(Vec::new, |b| b.to_vec());
    let bytes = from_base64url(sealed).map_or_else(Vec::new, |b| b.to_vec());
    let (ids, _) = members(rows, &chat);
    let people = people(rows, &ids);
    let key = key_of(rows, &rules::sealed_key_ref(&bytes));
    let device = sid.and_then(|sid| session_device(rows, user, sid));
    let candidate = rules::Sealed {
        dm: &chat,
        author: user,
        people: &people,
        bytes: &bytes,
        key: key.as_ref(),
        session_device: device.as_deref(),
    };
    let revision = stored.revision.unwrap_or(0) as u32;
    let next = rules::edit_sealed(&log, id, &old, revision, &candidate)?;
    let message = &mut rows.chats.messages[at];
    if let Some(next) = next {
        message.sealed = Some(base64url(&bytes));
        message.revision = Some(i64::from(next));
        message.edited_at = Some(parsed(json!(TIME)));
        journal.push(format!("stored sealed {chat} {id}"));
    }
    Ok(message.clone())
}

fn post_records(
    rows: &mut Rows,
    journal: &mut Vec<String>,
    caller: &str,
    session_device: Option<&str>,
    encrypted_dms: bool,
    chat: &str,
    records: &[Vec<u8>],
) -> Result<(), Refused> {
    let (ids, group) = members(rows, chat);
    if !ids.iter().any(|id| id == caller) {
        return Err(rules::refused(403, "FORBIDDEN", "not a member"));
    }
    let people = people(rows, &ids);
    let post = rules::RecordsPost {
        dm: chat,
        caller,
        people: &people,
        group,
        session_device,
        encrypted_dms,
        blocked: rows.chats.blocked.contains(chat),
        now: rows.chats.now,
        time: TIME,
    };
    let log = rows.chats.logs.entry(chat.to_owned()).or_default();
    let before = log.records.len();
    let (_, refusal) = rules::post_records(log, &post, records);
    for stored in &log.records[before..] {
        let number = stored.record.number();
        let on = if stored.encrypted { "on" } else { "off" };
        journal.push(format!("stored record {chat} {number} {on}"));
    }
    refusal.map_or(Ok(()), Err)
}

/// While the setting is off, only someone with a device list keeps the e2ee routes.
fn available(rows: &Rows, user: &str, on: bool) -> Result<(), Refused> {
    if on || rows.lists.contains_key(user) {
        Ok(())
    } else {
        Err(rules::refused(403, "E2EE_OFF", "Encrypted chats are off"))
    }
}

impl Server {
    fn encrypted_dms(&self) -> bool {
        *self.setting.lock().unwrap() == Some(true)
    }

    fn write<T>(&self, work: impl FnOnce(&mut Rows, &mut Vec<String>) -> T) -> T {
        let mut stored = Vec::new();
        let answer = work(&mut self.rows.lock().unwrap(), &mut stored);
        self.journal.lock().unwrap().extend(stored);
        answer
    }

    /// Change how the server misbehaves.
    pub fn lie(&self, change: impl FnOnce(&mut Lies)) {
        change(&mut self.rows.lock().unwrap().chats.lies);
    }

    /// The records of a chat, whatever the server answers.
    pub fn log(&self, chat: &str) -> rules::Chat {
        let rows = self.rows.lock().unwrap();
        rows.chats.logs.get(chat).cloned().unwrap_or_default()
    }

    /// Store a record as its signer's own post would, without a session: what the other person
    /// does at any moment.
    pub fn add_record(&self, chat: &str, record: &[u8]) -> Result<(), Refused> {
        let text = |at: usize| {
            record
                .get(at..at + 16)
                .map(|b| uuid::Uuid::from_slice(b).unwrap().to_string())
        };
        let (signer, device) = (text(55).unwrap_or_default(), text(71));
        let on = self.encrypted_dms();
        let records = [record.to_vec()];
        self.write(|rows, journal| {
            post_records(
                rows,
                journal,
                &signer,
                device.as_deref(),
                on,
                chat,
                &records,
            )
        })
    }

    /// A readable message of `user`, as the socket's `sendDirectMessage` takes it.
    pub fn post_readable(&self, user: &str, body: &Value) -> Result<wire::MessageDto, Refused> {
        self.write(|rows, journal| post(rows, journal, user, None, body))
    }

    /// A readable edit, as `PATCH /messages/{id}` without a session takes it.
    pub fn edit_readable(
        &self,
        user: &str,
        id: &str,
        body: &Value,
    ) -> Result<wire::MessageDto, Refused> {
        self.write(|rows, journal| edit(rows, journal, user, None, id, body))
    }

    /// Whether a message takes a reaction or a file.
    pub fn takes_content(&self, id: &str) -> Result<(), Refused> {
        let rows = self.rows.lock().unwrap();
        let chat = rows
            .chats
            .messages
            .iter()
            .find(|m| m.id == id)
            .and_then(|m| m.direct_message_group_id.as_deref());
        let encrypted = chat
            .and_then(|chat| rows.chats.logs.get(chat))
            .is_some_and(rules::Chat::encrypted);
        if encrypted && !rows.chats.lies.takes_readable {
            Err(rules::CHAT_ENCRYPTED)
        } else {
            Ok(())
        }
    }

    /// The messages of a chat as the server answers them, oldest first.
    pub fn messages(&self, chat: &str) -> Vec<wire::MessageDto> {
        let rows = self.rows.lock().unwrap();
        rows.chats
            .messages
            .iter()
            .filter(|m| m.direct_message_group_id.as_deref() == Some(chat))
            .map(|m| shown(&rows, m.clone()))
            .collect()
    }
}

// The device calls of `E2eeBackend`, each as `Server::ask` does them.

impl Server {
    pub(super) async fn records(
        &self,
        session: &semaphore_core::backend::E2eeSession,
        chat: String,
    ) -> Result<wire::DmEncryptionDto, E2eeCallError> {
        let on = self.encrypted_dms();
        self.ask("records", session, |rows| {
            available(rows, &session.user, on).map_err(|r| call_error(&r))?;
            if !members(rows, &chat).0.contains(&session.user) {
                return Err(super::failed(Some(403), Some("FORBIDDEN")));
            }
            Ok(records_dto(rows, &chat))
        })
        .await
    }

    pub(super) async fn take_records(
        &self,
        session: &semaphore_core::backend::E2eeSession,
        chat: String,
        records: Vec<String>,
    ) -> Result<wire::DmEncryptionDto, E2eeCallError> {
        let on = self.encrypted_dms();
        let mut stored = Vec::new();
        let answer = self
            .ask("post_records", session, |rows| {
                let bytes: Vec<Vec<u8>> = records
                    .iter()
                    .map(|r| from_base64url(r).map_or_else(Vec::new, |b| b.to_vec()))
                    .collect();
                let user = &session.user;
                let device = session_device(rows, user, &session.session);
                available(rows, user, on)
                    .and_then(|()| {
                        let device = device.as_deref();
                        post_records(rows, &mut stored, user, device, on, &chat, &bytes)
                    })
                    .map_err(|r| call_error(&r))?;
                Ok(records_dto(rows, &chat))
            })
            .await;
        self.journal.lock().unwrap().extend(stored);
        answer
    }

    pub(super) async fn take_key(
        &self,
        session: &semaphore_core::backend::E2eeSession,
        body: wire::PostEeKeyDto,
    ) -> Result<wire::EeKeyStoredDto, E2eeCallError> {
        let on = self.encrypted_dms();
        let body = serde_json::to_value(body).unwrap();
        let mut stored = None;
        let answer = self
            .ask("post_key", session, |rows| {
                let user = session.user.as_str();
                let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
                let bytes = |value: &Value| {
                    let decoded = value.as_str().and_then(from_base64url);
                    decoded.map_or_else(Vec::new, |b| b.to_vec())
                };
                let (chat, device) = (text(&body["dm"]), text(&body["device"]));
                let header = bytes(&body["header"]);
                let seals: Vec<(String, String, Vec<u8>)> = body["seals"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|s| (text(&s["user"]), text(&s["device"]), bytes(&s["sealed"])))
                    .collect();
                let refuse = |r: Refused| call_error(&r);
                available(rows, user, on).map_err(refuse)?;
                let (ids, group) = members(rows, &chat);
                if !ids.iter().any(|id| id == user) {
                    return Err(super::failed(Some(404), Some("NOT_FOUND")));
                }
                if group {
                    return Err(super::failed(Some(400), Some("BAD_REQUEST")));
                }
                if rows.chats.blocked.contains(&chat) {
                    return Err(refuse(rules::DM_BLOCKED));
                }
                let people = people(rows, &ids);
                let row = session_row(rows, user, &session.session);
                let now = rows.chats.now;
                let post = rules::KeyPost {
                    dm: &chat,
                    caller: user,
                    device: &device,
                    people: &people,
                    session_row: row.as_ref().map(|(d, listed)| (d.as_str(), *listed)),
                    header: &header,
                    seals: &seals,
                    now,
                };
                let key_ref = base64url(semaphore_e2ee::key_ref(&header).as_bytes());
                let existing = key_of(rows, &key_ref);
                let recent = rows
                    .keys
                    .iter()
                    .filter_map(|k| key_of(rows, &k.key_ref))
                    .filter(|k| k.dm == chat && k.device == device && k.made > now - DAY)
                    .count();
                let log = rows.chats.logs.get(&chat).cloned().unwrap_or_default();
                let (key_ref, key) =
                    rules::post_key(&log, &post, existing.as_ref(), recent).map_err(refuse)?;
                if let Some(key) = key {
                    rows.chats.key_times.insert(key_ref.clone(), now);
                    rows.keys.push(FakeKey {
                        key_ref: key_ref.clone(),
                        header: base64url(&header),
                        seals: key
                            .seals
                            .iter()
                            .map(|(_, d, sealed)| (d.clone(), base64url(sealed)))
                            .collect(),
                    });
                    stored = Some(format!("stored key {key_ref}"));
                }
                Ok(parsed(
                    json!({ "ref": key_ref, "header": base64url(&header) }),
                ))
            })
            .await;
        self.journal.lock().unwrap().extend(stored);
        answer
    }

    pub(super) async fn drop_seal(
        &self,
        session: &semaphore_core::backend::E2eeSession,
        key_ref: String,
        device: String,
    ) -> Result<(), E2eeCallError> {
        let mut deleted = false;
        let answer = self
            .ask("delete_seal", session, |rows| {
                let own = device_of(rows, &session.session)
                    .ok_or_else(|| super::failed(Some(400), Some("BAD_REQUEST")))?;
                if own != device {
                    return Err(super::failed(Some(403), Some("FORBIDDEN")));
                }
                for key in rows.keys.iter_mut().filter(|k| k.key_ref == key_ref) {
                    deleted |= key.seals.remove(&own).is_some();
                }
                Ok(())
            })
            .await;
        if deleted {
            let line = format!("deleted seal {key_ref} {device}");
            self.journal.lock().unwrap().push(line);
        }
        answer
    }

    pub(super) async fn take_message(
        &self,
        session: &semaphore_core::backend::E2eeSession,
        body: wire::CreateMessageDto,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        let body = serde_json::to_value(body).unwrap();
        let mut stored = Vec::new();
        let answer = self
            .ask("post_message", session, |rows| {
                let sid = Some(session.session.as_str());
                let sent = post(rows, &mut stored, &session.user, sid, &body)
                    .map_err(|r| call_error(&r))?;
                Ok(shown(rows, sent))
            })
            .await;
        self.journal.lock().unwrap().extend(stored);
        answer
    }

    pub(super) async fn take_edit(
        &self,
        session: &semaphore_core::backend::E2eeSession,
        id: String,
        body: wire::UpdateMessageDto,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        let body = serde_json::to_value(body).unwrap();
        let mut stored = Vec::new();
        let answer = self
            .ask("edit_message", session, |rows| {
                let sid = Some(session.session.as_str());
                let edited = edit(rows, &mut stored, &session.user, sid, &id, &body)
                    .map_err(|r| call_error(&r))?;
                Ok(shown(rows, edited))
            })
            .await;
        self.journal.lock().unwrap().extend(stored);
        answer
    }

    pub(super) async fn one_message(
        &self,
        session: &semaphore_core::backend::E2eeSession,
        id: String,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        self.ask("message", session, |rows| {
            let found = rows.chats.messages.iter().find(|m| m.id == id).cloned();
            found
                .map(|m| shown(rows, m))
                .ok_or_else(|| super::failed(Some(404), Some("NOT_FOUND")))
        })
        .await
    }
}
