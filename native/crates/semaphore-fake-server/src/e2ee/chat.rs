//! Encrypted chats on the fake: the records, new sending keys, and sealed messages and edits.
//! What is checked is [`crate::chat_rules`]; here is what it is checked against.
//!
//! No lock of `data` is taken while the e2ee lock is held.

use super::{
    DeviceRow, DeviceStatus, E2ee, Refusal, decode_base64url, latest_session_device, uuid_bytes,
};
use crate::chat_rules::{self as rules, Person};
use crate::messages::{self, SendBody};
use crate::{Inner, lock};
use semaphore_e2ee::{List, UserId, base64url};
use semaphore_wire::types::MessageDto;
use serde_json::{Value, json};

/// `E2EE_READY_WITHIN_DAYS`, in seconds.
const READY_WITHIN: i64 = 14 * 24 * 60 * 60;
const DAY: i64 = 24 * 60 * 60;

impl From<rules::Refused> for Refusal {
    fn from(refused: rules::Refused) -> Self {
        let fields = rules::extra_fields(&refused.extra);
        let mut refusal = Refusal::new(refused.status, refused.code, refused.message);
        if !fields.is_empty() {
            let fields = fields.into_iter().map(|(k, v)| (k.to_owned(), v));
            refusal.extra = Some(Value::Object(fields.collect()));
        }
        refusal
    }
}

fn invalid() -> Refusal {
    Refusal::new(
        400,
        "VALIDATION_FAILED",
        "The request does not match the contract",
    )
}

/// The members of a DM and whether it is a group, if `user` is one of them.
fn dm(inner: &Inner, dm_id: &str, user: &str) -> Option<(Vec<String>, bool)> {
    let data = lock(&inner.data);
    let group = data.social.dm_groups.iter().find(|g| g.id == dm_id)?;
    let mut members: Vec<String> = group.members.iter().map(|m| m.user_id.clone()).collect();
    members.sort();
    members.dedup();
    members
        .iter()
        .any(|m| m == user)
        .then_some((members, group.is_group))
}

/// A block between the two people of a DM.
fn blocked(inner: &Inner, members: &[String]) -> bool {
    blocks_between(&lock(&inner.data), members)
}

fn blocks_between(data: &crate::Data, members: &[String]) -> bool {
    members.len() == 2
        && data.social.blocks.iter().any(|(blocker, other)| {
            blocker != other && members.contains(blocker) && members.contains(other)
        })
}

/// Whether a block stands between the two people of this DM.
pub(crate) fn dm_blocked(data: &crate::Data, dm_id: &str) -> bool {
    let group = data.social.dm_groups.iter().find(|g| g.id == dm_id);
    group.is_some_and(|group| {
        let mut members: Vec<String> = group.members.iter().map(|m| m.user_id.clone()).collect();
        members.sort();
        members.dedup();
        blocks_between(data, &members)
    })
}

/// `assertMayStillWrite`, for an edit of either form: the author, of a message not removed, with
/// no block in the DM.
pub(crate) fn may_still_write(
    inner: &Inner,
    user: &str,
    message_id: &str,
) -> Result<MessageDto, rules::Refused> {
    let data = lock(&inner.data);
    let message = messages::find_message(&data, message_id)
        .ok_or_else(|| rules::refused(404, "NOT_FOUND", "Message not found"))?;
    if message.author_id.as_deref() != Some(user) {
        return Err(rules::refused(
            403,
            "FORBIDDEN",
            "Only the author can modify this message",
        ));
    }
    if message.deleted_at.is_some() {
        return Err(rules::refused(403, "FORBIDDEN", "This message was removed"));
    }
    let dm_id = message.direct_message_group_id.as_deref();
    if dm_id.is_some_and(|dm| dm_blocked(&data, dm)) {
        return Err(rules::DM_BLOCKED);
    }
    Ok(message)
}

fn people(state: &E2ee, members: &[String], now: i64) -> Vec<Person> {
    members
        .iter()
        .map(|id| {
            let mut rows: Vec<_> = state
                .lists
                .iter()
                .filter(|row| row.user_id == *id)
                .collect();
            rows.sort_by_key(|row| row.generation);
            let user = UserId::new(uuid_bytes(id).unwrap_or_default());
            let apps: Vec<&DeviceRow> = state
                .devices
                .iter()
                .filter(|d| d.user_id == *id && d.role == 1 && d.status == DeviceStatus::Listed)
                .collect();
            Person {
                id: id.clone(),
                lists: rows
                    .iter()
                    .filter_map(|row| List::read(user, &row.bytes).ok())
                    .collect(),
                listed_app: !apps.is_empty(),
                used_lately: apps.iter().any(|d| {
                    d.last_used_at
                        .is_some_and(|at| at.as_second() > now - READY_WITHIN)
                }),
            }
        })
        .collect()
}

/// The listed app device the session stands on.
fn session_device(state: &E2ee, user: &str, session: Option<&str>) -> Option<String> {
    latest_session_device(state, user, session?)
        .filter(|row| row.role == 1 && row.status == DeviceStatus::Listed)
        .map(|row| row.id.clone())
}

/// Whether readable content for this DM is refused.
pub(crate) fn refuses_readable(inner: &Inner, dm_id: &str) -> bool {
    let state = lock(&inner.e2ee);
    !state.takes_readable && state.chats.get(dm_id).is_some_and(|c| c.encrypted())
}

/// Whether a message takes a file: as for a readable edit, never a sealed message.
pub(crate) fn takes_file(inner: &Inner, message_id: &str) -> Result<(), Refusal> {
    takes_edit(inner, message_id)
        .map_err(|(status, code, message)| Refusal::new(status, code, message))
}

/// Whether a message takes a reaction.
pub(crate) fn takes_content(inner: &Inner, message_id: &str) -> Result<(), Refusal> {
    let message = messages::find_message(&lock(&inner.data), message_id);
    match message.and_then(|m| m.direct_message_group_id) {
        Some(dm) if refuses_readable(inner, &dm) => Err(rules::CHAT_ENCRYPTED.into()),
        _ => Ok(()),
    }
}

/// Whether a message takes a readable edit.
pub(crate) fn takes_edit(
    inner: &Inner,
    message_id: &str,
) -> Result<(), (u16, &'static str, &'static str)> {
    let message = messages::find_message(&lock(&inner.data), message_id);
    let Some(message) = message else {
        return Ok(());
    };
    let Some(dm) = &message.direct_message_group_id else {
        return Ok(());
    };
    let state = lock(&inner.e2ee);
    let chat = state.chats.get(dm).cloned().unwrap_or_default();
    match rules::edit_readable(&chat, message.sealed.is_some()) {
        Err(refused) if !state.takes_readable || message.sealed.is_some() => {
            Err((refused.status, refused.code, refused.message))
        }
        _ => Ok(()),
    }
}

// ----- Records ---------------------------------------------------------------------------------

fn not_a_member() -> Refusal {
    Refusal::forbidden("You are not a member of this DM group")
}

fn records_json((records, times): (Vec<String>, Vec<String>)) -> Value {
    json!({ "records": records, "times": times })
}

pub(crate) fn get_records(inner: &Inner, user: &str, dm_id: &str) -> Result<Value, Refusal> {
    dm(inner, dm_id, user).ok_or_else(not_a_member)?;
    let state = lock(&inner.e2ee);
    let chat = state.chats.get(dm_id).cloned().unwrap_or_default();
    Ok(records_json(chat.dto(usize::MAX)))
}

pub(crate) fn post_records(
    inner: &Inner,
    user: &str,
    session: &str,
    dm_id: &str,
    body: &Value,
) -> Result<Value, Refusal> {
    let items = body["records"].as_array().ok_or_else(invalid)?;
    if items.is_empty() || items.len() > rules::MAX_RECORDS_PER_REQUEST {
        return Err(invalid());
    }
    let mut records = Vec::with_capacity(items.len());
    for item in items {
        let text = item.as_str().filter(|text| text.len() <= 4096);
        records.push(decode_base64url(text.ok_or_else(invalid)?, "record")?);
    }
    let _writes = lock(&inner.chat_writes);
    let (members, group) = dm(inner, dm_id, user).ok_or_else(not_a_member)?;
    let blocked = blocked(inner, &members);
    let encrypted_dms = lock(&inner.accounts).encrypted_dms();
    let now = inner.now();
    let (stored, refusal, dto) = {
        let mut state = lock(&inner.e2ee);
        let people = people(&state, &members, now.as_second());
        let device = session_device(&state, user, Some(session));
        let post = rules::RecordsPost {
            dm: dm_id,
            caller: user,
            people: &people,
            group,
            session_device: device.as_deref(),
            encrypted_dms,
            blocked,
            now: now.as_second(),
            time: &now.to_string(),
        };
        let chat = state.chats.entry(dm_id.to_owned()).or_default();
        let (stored, refusal) = rules::post_records(chat, &post, &records);
        (stored, refusal, chat.dto(usize::MAX))
    };
    if stored > 0 {
        inner.emit_to_users(
            &members,
            "dmEncryptionChanged",
            json!({ "directMessageGroupId": dm_id }),
        );
    }
    let Some(refused) = refusal else {
        return Ok(records_json(dto));
    };
    let with_records = matches!(refused.code, "E2EE_CHANGE_STALE" | "E2EE_SIGNER_UNKNOWN");
    let mut refusal = Refusal::from(refused);
    if with_records {
        refusal.extra = Some(records_json(dto));
    }
    Err(refusal)
}

// ----- Sending keys ----------------------------------------------------------------------------

pub(crate) fn post_key(
    inner: &Inner,
    user: &str,
    session: &str,
    body: &Value,
) -> Result<Value, Refusal> {
    let text = |value: &Value| value.as_str().map(str::to_owned).ok_or_else(invalid);
    let dm_id = text(&body["dm"])?;
    let device = text(&body["device"])?;
    let header = decode_base64url(&text(&body["header"])?, "header")?;
    let items = body["seals"].as_array().ok_or_else(invalid)?;
    let mut seals = Vec::with_capacity(items.len());
    for item in items {
        let sealed = decode_base64url(&text(&item["sealed"])?, "seals")?;
        if sealed.len() != 81 {
            return Err(Refusal::bad_request("seals is not 81 bytes"));
        }
        seals.push((text(&item["user"])?, text(&item["device"])?, sealed));
    }

    let missing = || Refusal::not_found("Direct message not found");
    let (members, group) = dm(inner, &dm_id, user).ok_or_else(missing)?;
    if group || members.len() != 2 {
        return Err(Refusal::bad_request(
            "Encrypted keys need a two-person direct message",
        ));
    }
    if blocked(inner, &members) {
        return Err(rules::DM_BLOCKED.into());
    }
    let now = inner.now().as_second();
    let mut state = lock(&inner.e2ee);
    let people = people(&state, &members, now);
    let row = latest_session_device(&state, user, session).map(|row| {
        let listed = row.role == 1 && row.status == DeviceStatus::Listed;
        (row.id.clone(), listed)
    });
    let post = rules::KeyPost {
        dm: &dm_id,
        caller: user,
        device: &device,
        people: &people,
        session_row: row.as_ref().map(|(id, listed)| (id.as_str(), *listed)),
        header: &header,
        seals: &seals,
        now,
    };
    let key_ref = base64url(semaphore_e2ee::key_ref(&header).as_bytes());
    let existing = state.keys.rows.iter().find(|k| k.key_ref == key_ref);
    let recent = state
        .keys
        .rows
        .iter()
        .filter(|k| k.dm == dm_id && k.user == user && k.device == device && k.made > now - DAY)
        .count();
    let chat = state.chats.get(&dm_id).cloned().unwrap_or_default();
    let (key_ref, key) = rules::post_key(&chat, &post, existing, recent)?;
    if let Some(key) = key {
        state.keys.store(key);
    }
    Ok(json!({ "ref": key_ref, "header": base64url(&header) }))
}

/// Delete the seal of the caller's own current session device.
pub(crate) fn delete_seal(
    inner: &Inner,
    user: &str,
    session: &str,
    key_ref: &str,
    device: Option<&str>,
) -> Result<(), Refusal> {
    let mut state = lock(&inner.e2ee);
    let own = latest_session_device(&state, user, session)
        .map(|row| row.id.clone())
        .ok_or_else(|| Refusal::bad_request("No current session device"))?;
    if device.is_some_and(|device| device != own) {
        return Err(Refusal::forbidden(
            "Only the current session device may delete its seal",
        ));
    }
    for key in state.keys.rows.iter_mut().filter(|k| k.key_ref == key_ref) {
        key.seals.retain(|(u, d, _)| u != user || *d != own);
    }
    Ok(())
}

// ----- Sealed messages -------------------------------------------------------------------------

fn message_json(message: &MessageDto) -> Value {
    serde_json::to_value(message).expect("a message serializes")
}

/// `POST /messages/dm` with `sealed`.
pub(crate) fn post_sealed(
    inner: &Inner,
    author: &str,
    session: Option<&str>,
    body: &SendBody,
) -> Result<Value, Refusal> {
    let bytes = decode_base64url(body.sealed.as_deref().unwrap_or_default(), "sealed")?;
    let id = rules::sealed_post(
        &bytes,
        !body.spans.is_empty(),
        body.pending_attachments.is_some_and(|n| n > 0),
        body.client_nonce.as_deref(),
    )?;
    let _writes = lock(&inner.chat_writes);
    let dm_id = body.direct_message_group_id.clone().unwrap_or_default();
    let (members, _) = dm(inner, &dm_id, author).ok_or_else(not_a_member)?;
    if let Some(sent) = messages::sent_before(inner, author, &dm_id, &id)? {
        return Ok(message_json(&sent));
    }
    if blocked(inner, &members) {
        return Err(rules::DM_BLOCKED.into());
    }
    messages::check_quote(inner, &dm_id, body.reply_to_id.as_deref())?;
    if messages::find_message(&lock(&inner.data), &id).is_some() {
        return Err(rules::ID_TAKEN.into());
    }
    {
        let state = lock(&inner.e2ee);
        let people = people(&state, &members, inner.now().as_second());
        let key_ref = rules::sealed_key_ref(&bytes);
        let device = session_device(&state, author, session);
        let chat = state.chats.get(&dm_id).cloned().unwrap_or_default();
        let sealed = rules::Sealed {
            dm: &dm_id,
            author,
            people: &people,
            bytes: &bytes,
            key: state.keys.rows.iter().find(|k| k.key_ref == key_ref),
            session_device: device.as_deref(),
        };
        rules::post_sealed(&chat, &id, &sealed)?;
    }
    let reply_to = body.reply_to_id.clone();
    let sent = messages::store_sealed(inner, author, &dm_id, &id, &bytes, reply_to);
    Ok(message_json(&sent))
}

/// `PATCH /messages/{id}` with `sealed`; `readable` says spans or pending files came with it.
pub(crate) fn edit_sealed(
    inner: &Inner,
    editor: &str,
    session: Option<&str>,
    message_id: &str,
    sealed: &str,
    readable: bool,
) -> Result<Value, Refusal> {
    let _writes = lock(&inner.chat_writes);
    let message = may_still_write(inner, editor, message_id)?;
    rules::nothing_readable(readable, false)?;
    let bytes = decode_base64url(sealed, "sealed")?;
    let stored = message.sealed.as_deref();
    let (Some(dm_id), Some(stored)) = (&message.direct_message_group_id, stored) else {
        return Err(rules::MESSAGE_NOT_ENCRYPTED.into());
    };
    let stored = decode_base64url(stored, "sealed")?;
    let revision = message.revision.unwrap_or(0) as u32;
    let (members, _) = dm(inner, dm_id, editor).ok_or_else(not_a_member)?;
    let next = {
        let state = lock(&inner.e2ee);
        let people = people(&state, &members, inner.now().as_second());
        let key_ref = rules::sealed_key_ref(&bytes);
        let device = session_device(&state, editor, session);
        let chat = state.chats.get(dm_id).cloned().unwrap_or_default();
        let sealed = rules::Sealed {
            dm: dm_id,
            author: editor,
            people: &people,
            bytes: &bytes,
            key: state.keys.rows.iter().find(|k| k.key_ref == key_ref),
            session_device: device.as_deref(),
        };
        rules::edit_sealed(&chat, message_id, &stored, revision, &sealed)?
    };
    let Some(next) = next else {
        return Ok(message_json(&message));
    };
    let updated = messages::store_sealed_edit(inner, message_id, &bytes, next)
        .ok_or_else(|| Refusal::not_found("Message not found"))?;
    inner.emit_to_users(
        &members,
        "updateMessage",
        json!({ "message": message_json(&updated) }),
    );
    Ok(message_json(&updated))
}
