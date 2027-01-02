//! Encrypted DMs (backend `e2ee.service.ts`, `e2ee-keys.service.ts`): the per-user device rows,
//! all generations of their signed lists, handover notes, and in [`keys`] sending keys.
//!
//! Every list and entry is checked with `semaphore-e2ee`; session proofs, consents and device
//! ids use its verifiers and helpers too. The fake keeps no locks or retries of the backend's
//! transactions: each call runs under the one e2ee lock.

pub(crate) mod chat;
pub(crate) mod keys;

use crate::{Inner, lock};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::Timestamp;
use semaphore_e2ee::rules::ConsentFact;
use semaphore_e2ee::{
    DeviceId, Hash, Head, List, ListError, Outcome, Role, SealKey, SessionId, SignKey, UserId,
    check_session, device_id,
};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};

/// A person may have this many waiting devices (`E2EE_MAX_WAITING_DEVICES`).
pub(crate) const MAX_WAITING_DEVICES: usize = 20;
/// The most lists kept per person (`E2EE_MAX_LISTS`).
const MAX_LISTS: usize = 50;
/// All list bytes together (`E2EE_MAX_ALL_LISTS_BYTES`).
const MAX_ALL_LISTS_BYTES: usize = 1024 * 1024;
/// A generation more than this ahead of the server clock is refused.
const GENERATION_AHEAD_SECONDS: i64 = 24 * 60 * 60;
const NOTE_OVERHEAD: usize = 82 + 32 + 16 + 64;
const NOTE_MAX_JSON: usize = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeviceStatus {
    Waiting,
    Listed,
    Removed,
    Replaced,
}

impl DeviceStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Listed => "listed",
            Self::Removed => "removed",
            Self::Replaced => "replaced",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DeviceRow {
    pub id: String,
    pub user_id: String,
    pub role: u8,
    pub sign_key: [u8; 32],
    pub seal_key: [u8; 32],
    pub consent: Option<[u8; 64]>,
    pub status: DeviceStatus,
    pub session_id: Option<String>,
    pub last_used_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub seq: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct ListRow {
    pub user_id: String,
    pub generation: u32,
    pub bytes: Vec<u8>,
    pub number: u32,
    pub head: [u8; 40],
    pub identity: [u8; 32],
}

impl ListRow {
    fn from_list(user_id: &str, list: &List) -> Self {
        Self {
            user_id: user_id.to_owned(),
            generation: list.generation(),
            bytes: list.bytes().to_vec(),
            number: list.number(),
            head: list.head().to_bytes(),
            identity: *list.identity().as_bytes(),
        }
    }

    fn head(&self) -> Head {
        Head::from_bytes(&self.head)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct HandoverRow {
    pub user_id: String,
    pub device_id: String,
    pub note: Vec<u8>,
    pub created_at: Timestamp,
}

pub(crate) struct E2ee {
    pub lists: Vec<ListRow>,
    pub devices: Vec<DeviceRow>,
    pub notes: Vec<HandoverRow>,
    pub keys: keys::Keys,
    /// The on/off records of each DM.
    pub chats: HashMap<String, crate::chat_rules::Chat>,
    /// The server takes readable content in an encrypted chat, as one that misbehaves would.
    pub takes_readable: bool,
    next_seq: u64,
}

impl E2ee {
    pub fn new() -> Self {
        Self {
            lists: Vec::new(),
            devices: Vec::new(),
            notes: Vec::new(),
            keys: keys::Keys::default(),
            chats: HashMap::new(),
            takes_readable: false,
            next_seq: 0,
        }
    }

    fn next_seq(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    fn newest_row(&self, user_id: &str) -> Option<&ListRow> {
        self.lists
            .iter()
            .filter(|row| row.user_id == user_id)
            .max_by_key(|row| row.generation)
    }

    fn row_for_generation(&self, user_id: &str, generation: u32) -> Option<usize> {
        self.lists
            .iter()
            .position(|row| row.user_id == user_id && row.generation == generation)
    }
}

/// A refusal from the e2ee routes, with the status and code the real server answers.
pub(crate) struct Refusal {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
    pub extra: Option<Value>,
}

impl Refusal {
    pub(crate) fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            extra: None,
        }
    }

    fn bad_request(message: impl Into<String>) -> Self {
        Self::new(400, "BAD_REQUEST", message)
    }

    fn forbidden(message: impl Into<String>) -> Self {
        Self::new(403, "FORBIDDEN", message)
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, "NOT_FOUND", message)
    }

    fn conflict(message: impl Into<String>) -> Self {
        Self::new(409, "CONFLICT", message)
    }

    fn internal(message: impl Into<String>) -> Self {
        Self::new(500, "INTERNAL", message)
    }

    fn list_conflict(user_id: &str, generation: u32, head: Head) -> Self {
        let mut refusal = Self::conflict("This device list has another head");
        refusal.extra = Some(json!({
            "userId": user_id,
            "generation": generation,
            "number": head.number,
            "head": b64(&head.to_bytes()),
        }));
        refusal
    }

    fn lists_full() -> Self {
        Self::new(
            409,
            "E2EE_LISTS_FULL",
            "This person has too many device lists",
        )
    }
}

// ----- Encoding and ids ------------------------------------------------------------------------

pub(crate) fn is_base64url(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn decode_base64url(value: &str, field: &str) -> Result<Vec<u8>, Refusal> {
    URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| Refusal::bad_request(format!("{field} is not valid base64url")))
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// A UUID as its 16 bytes: the hyphenated 36-character form, as `e2ee.uuidToBytes` takes.
pub(crate) fn uuid_bytes(text: &str) -> Option<[u8; 16]> {
    if text.len() != 36
        || text.as_bytes()[8] != b'-'
        || text.as_bytes()[13] != b'-'
        || text.as_bytes()[18] != b'-'
        || text.as_bytes()[23] != b'-'
    {
        return None;
    }
    let mut out = [0u8; 16];
    let mut at = 0;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < 36 {
        if i == 8 || i == 13 || i == 18 || i == 23 {
            i += 1;
            continue;
        }
        let high = hex_nibble(bytes[i])?;
        let low = hex_nibble(bytes[i + 1])?;
        out[at] = (high << 4) | low;
        at += 1;
        i += 2;
    }
    (at == 16).then_some(out)
}

fn uuid_text(bytes: [u8; 16]) -> String {
    uuid::Uuid::from_bytes(bytes).to_string()
}

fn user_id_bytes(user_id: &str) -> Result<UserId, Refusal> {
    uuid_bytes(user_id)
        .map(UserId::new)
        .ok_or_else(|| Refusal::bad_request("Not a user id"))
}

fn device_id_text(sign: &SignKey) -> String {
    uuid_text(*device_id(sign).as_bytes())
}

fn check_sign_key_bytes(bytes: &[u8], field: &str) -> Result<SignKey, Refusal> {
    let array: [u8; 32] = bytes
        .try_into()
        .map_err(|_| Refusal::bad_request(format!("{field} is not a valid sign key: length")))?;
    SignKey::new(array)
        .map_err(|error| Refusal::bad_request(format!("{field} is not a valid sign key: {error}")))
}

fn check_seal_key_bytes(bytes: &[u8], field: &str) -> Result<SealKey, Refusal> {
    let array: [u8; 32] = bytes
        .try_into()
        .map_err(|_| Refusal::bad_request(format!("{field} is not a valid seal key: length")))?;
    SealKey::new(array)
        .map_err(|error| Refusal::bad_request(format!("{field} is not a valid seal key: {error}")))
}

/// The JWT payload of an access token, or `None` when it is not a JWT.
pub(crate) fn jwt_payload(token: &str) -> Option<Value> {
    let mut parts = token.split('.');
    let (_header, payload, signature) = (parts.next()?, parts.next()?, parts.next()?);
    if signature.is_empty() || parts.next().is_some() {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(payload).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn jwt_sid(token: &str) -> Option<String> {
    jwt_payload(token)?
        .get("sid")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

// ----- List helpers ----------------------------------------------------------------------------

fn list_refusal_message(error: &ListError) -> String {
    if error.outcome() == Outcome::TooNew {
        "This device list uses a newer version of the format".to_owned()
    } else {
        format!("This device list is damaged: {error}")
    }
}

fn read_candidate_list(user: UserId, bytes: &[u8]) -> Result<List, Refusal> {
    List::read(user, bytes).map_err(|error| Refusal::bad_request(list_refusal_message(&error)))
}

fn read_stored_list(user: UserId, bytes: &[u8]) -> Result<List, Refusal> {
    List::read(user, bytes)
        .map_err(|error| Refusal::internal(format!("Stored device list is damaged: {error}")))
}

fn list_entries(list: &List, first: u32, last: u32) -> Vec<Vec<u8>> {
    (first..=last)
        .filter_map(|number| list.entry(number).map(<[u8]>::to_vec))
        .collect()
}

fn all_entries(list: &List) -> Vec<Vec<u8>> {
    list_entries(list, 1, list.number())
}

fn list_head_value(user_id: &str, head: &Head) -> Value {
    json!({
        "userId": user_id,
        "generation": head.generation,
        "number": head.number,
        "head": b64(&head.to_bytes()),
    })
}

fn list_head_with_unknown(user_id: &str, head: &Head, unknown: &[String]) -> Value {
    let mut value = list_head_value(user_id, head);
    if let Some(object) = value.as_object_mut() {
        object.insert("sessionUnknown".to_owned(), json!(unknown));
    }
    value
}

fn list_json(row: &ListRow) -> Value {
    json!({
        "userId": row.user_id,
        "generation": row.generation,
        "number": row.number,
        "entries": b64(&row.bytes),
        "head": b64(&row.head),
        "identity": b64(&row.identity),
    })
}

fn device_json(row: &DeviceRow) -> Value {
    json!({
        "id": row.id,
        "userId": row.user_id,
        "role": row.role,
        "signKey": b64(&row.sign_key),
        "sealKey": b64(&row.seal_key),
        "consent": row.consent.map(|consent| b64(&consent)),
        "status": row.status.as_str(),
        "sessionId": row.session_id,
        "lastUsedAt": row.last_used_at.map(|at| at.to_string()),
    })
}

fn handover_json(row: &HandoverRow) -> Value {
    json!({
        "deviceId": row.device_id,
        "note": b64(&row.note),
        "createdAt": row.created_at.to_string(),
    })
}

/// One list entry's fields (the layout `semaphore-e2ee`'s reader accepted).
struct ParsedEntry {
    kind: u8,
    role: u8,
    subject_sign: [u8; 32],
    subject_seal: [u8; 32],
    consent: Option<[u8; 64]>,
}

fn parse_entry(raw: &[u8]) -> ParsedEntry {
    let array = |start: usize, end: usize| -> [u8; 64] {
        let mut out = [0u8; 64];
        let slice = &raw[start..end];
        out[..slice.len()].copy_from_slice(slice);
        out
    };
    let kind = raw[3];
    let consent = if kind == 2 {
        let bytes = array(142, 206);
        let mut consent = [0u8; 64];
        consent.copy_from_slice(&bytes[..64]);
        Some(consent)
    } else {
        None
    };
    let sign = array(46, 78);
    let seal = array(78, 110);
    ParsedEntry {
        kind,
        role: raw[4],
        subject_sign: sign[..32].try_into().expect("32 bytes"),
        subject_seal: seal[..32].try_into().expect("32 bytes"),
        consent,
    }
}

fn last_entry_of(list: &List, sign: &SignKey) -> Option<(u8, SealKey)> {
    for number in (1..=list.number()).rev() {
        let raw = list.entry(number)?;
        let parsed = parse_entry(raw);
        if parsed.subject_sign == *sign.as_bytes() {
            let role = if parsed.role == 2 { 2 } else { 1 };
            let seal = SealKey::new(parsed.subject_seal).ok()?;
            return Some((role, seal));
        }
    }
    None
}

fn active_entry_of(list: &List, sign: &SignKey) -> Option<(u8, SealKey)> {
    list.active()
        .iter()
        .find(|active| active.sign == *sign)
        .map(|active| {
            let role = if active.role == Role::Recovery { 2 } else { 1 };
            (role, active.seal)
        })
}

// ----- Guard and reads -------------------------------------------------------------------------

/// While the setting is off, only someone who already has a device list keeps the e2ee routes.
pub(crate) fn assert_available(inner: &Inner, user_id: &str) -> Result<(), Refusal> {
    if lock(&inner.accounts).encrypted_dms() {
        return Ok(());
    }
    let has_list = lock(&inner.e2ee)
        .lists
        .iter()
        .any(|row| row.user_id == user_id);
    if has_list {
        Ok(())
    } else {
        Err(Refusal::new(
            403,
            "E2EE_OFF",
            "Encrypted chats are off on this server",
        ))
    }
}

pub(crate) fn get_me(inner: &Inner, user_id: &str, session_id: Option<&str>) -> Value {
    let now = inner.now();
    let mut state = lock(&inner.e2ee);
    if let Some(session_id) = session_id {
        for row in state
            .devices
            .iter_mut()
            .filter(|row| row.user_id == user_id && row.session_id.as_deref() == Some(session_id))
        {
            row.last_used_at = Some(now);
        }
    }

    let mut lists: Vec<&ListRow> = state
        .lists
        .iter()
        .filter(|row| row.user_id == user_id)
        .collect();
    lists.sort_by_key(|row| row.generation);
    let mut devices: Vec<&DeviceRow> = state
        .devices
        .iter()
        .filter(|row| row.user_id == user_id)
        .collect();
    devices.sort_by_key(|row| (row.created_at, row.seq));

    json!({
        "lists": lists.iter().map(|row| list_json(row)).collect::<Vec<_>>(),
        "devices": devices.iter().map(|row| device_json(row)).collect::<Vec<_>>(),
        "now": now.as_millisecond() / 1000,
        "sealed": false,
    })
}

fn shares_dm(inner: &Inner, caller_id: &str, target_id: &str) -> bool {
    let data = lock(&inner.data);
    data.social.dm_groups.iter().any(|group| {
        group
            .members
            .iter()
            .any(|member| member.user_id == caller_id)
            && group
                .members
                .iter()
                .any(|member| member.user_id == target_id)
    })
}

pub(crate) fn get_lists(inner: &Inner, caller_id: &str, user_ids: &[String]) -> Vec<Value> {
    let mut wanted: Vec<String> = Vec::new();
    for id in user_ids {
        if !wanted.contains(id) {
            wanted.push(id.clone());
        }
    }
    if wanted.is_empty() {
        return Vec::new();
    }

    let mut allowed: BTreeSet<String> = BTreeSet::new();
    if wanted.iter().any(|id| id == caller_id) {
        allowed.insert(caller_id.to_owned());
    }
    let others: Vec<&String> = wanted.iter().filter(|id| *id != caller_id).collect();
    if !others.is_empty() {
        let data = lock(&inner.data);
        for group in &data.social.dm_groups {
            if !group
                .members
                .iter()
                .any(|member| member.user_id == caller_id)
            {
                continue;
            }
            for member in &group.members {
                if member.user_id != caller_id
                    && others.iter().any(|id| id.as_str() == member.user_id)
                {
                    allowed.insert(member.user_id.clone());
                }
            }
        }
    }
    if allowed.is_empty() {
        return Vec::new();
    }

    let state = lock(&inner.e2ee);
    let mut rows: Vec<&ListRow> = state
        .lists
        .iter()
        .filter(|row| allowed.contains(&row.user_id))
        .collect();
    rows.sort_by(|a, b| {
        (a.user_id.as_str(), a.generation).cmp(&(b.user_id.as_str(), b.generation))
    });
    rows.iter().map(|row| list_json(row)).collect()
}

// ----- Register device -------------------------------------------------------------------------

pub(crate) struct RegisterInput<'a> {
    pub sign_key: &'a str,
    pub seal_key: &'a str,
    pub proof: &'a str,
    pub consent: Option<&'a str>,
}

pub(crate) fn register_device(
    inner: &Inner,
    user_id: &str,
    session_id: &str,
    input: RegisterInput<'_>,
) -> Result<Value, Refusal> {
    let sign_bytes = decode_base64url(input.sign_key, "signKey")?;
    let sign_key = check_sign_key_bytes(&sign_bytes, "signKey")?;
    let seal_bytes = decode_base64url(input.seal_key, "sealKey")?;
    let seal_key = check_seal_key_bytes(&seal_bytes, "sealKey")?;
    let proof = decode_base64url(input.proof, "proof")?;
    let consent_bytes = match input.consent {
        Some(value) => Some(decode_base64url(value, "consent")?),
        None => None,
    };

    let user = user_id_bytes(user_id)?;
    let session_bytes = uuid_bytes(session_id)
        .ok_or_else(|| Refusal::bad_request("The proof does not fit this session"))?;
    check_session(
        user,
        SessionId::new(session_bytes),
        Role::App,
        &sign_key,
        &seal_key,
        &proof,
    )
    .map_err(|_| Refusal::bad_request("The proof does not fit this session"))?;

    if inner.user_entity(user_id).is_none() {
        return Err(Refusal::not_found("User not found"));
    }

    let device_id = device_id_text(&sign_key);
    let now = inner.now();
    let mut state = lock(&inner.e2ee);

    let stored_row = state.newest_row(user_id).cloned();
    let stored_list = match &stored_row {
        Some(row) => Some(read_stored_list(user, &row.bytes)?),
        None => None,
    };
    let existing = state
        .devices
        .iter()
        .find(|row| row.user_id == user_id && row.id == device_id)
        .cloned();

    let active = stored_list
        .as_ref()
        .and_then(|list| active_entry_of(list, &sign_key));
    let last = stored_list
        .as_ref()
        .and_then(|list| last_entry_of(list, &sign_key));
    let known = if active.is_some() {
        active
    } else if last.is_some() {
        last
    } else {
        existing.as_ref().and_then(|row| {
            if row.status != DeviceStatus::Waiting {
                let seal = SealKey::new(row.seal_key).ok()?;
                Some((row.role, seal))
            } else {
                None
            }
        })
    };
    if let Some((known_role, known_seal)) = known
        && (known_role != 1 || known_seal.as_bytes() != seal_key.as_bytes())
    {
        return Err(Refusal::conflict(
            "This device has other keys or another role",
        ));
    }

    let mut status = DeviceStatus::Waiting;
    if let Some(_list) = &stored_list {
        if active.is_some() {
            status = DeviceStatus::Listed;
        } else if last.is_some() {
            status = DeviceStatus::Removed;
        } else if let Some(row) = &existing {
            status = row.status;
        }
        if active.is_none() && status == DeviceStatus::Listed {
            status = DeviceStatus::Waiting;
        }
    }

    let mut stored_consent: Option<[u8; 64]> = None;
    if let Some(list) = &stored_list {
        let optional = matches!(status, DeviceStatus::Listed | DeviceStatus::Replaced);
        if consent_bytes.is_none() && !optional {
            return Err(Refusal::bad_request("Consent is needed for this list"));
        }
        let verified = match &consent_bytes {
            Some(bytes) => {
                let array: [u8; 64] = bytes
                    .as_slice()
                    .try_into()
                    .map_err(|_| Refusal::bad_request("The consent does not fit this list"))?;
                if ConsentFact::of(list, Role::App, &sign_key, &seal_key, &array).is_none() {
                    return Err(Refusal::bad_request("The consent does not fit this list"));
                }
                Some(array)
            }
            None => None,
        };
        if status == DeviceStatus::Replaced {
            stored_consent = existing.as_ref().and_then(|row| row.consent);
        } else {
            stored_consent = verified.or_else(|| existing.as_ref().and_then(|row| row.consent));
        }
    }

    // A session stands on one device row.
    state.devices.retain(|row| {
        !(row.user_id == user_id
            && row.session_id.as_deref() == Some(session_id)
            && row.id != device_id
            && row.status == DeviceStatus::Waiting)
    });
    for row in state.devices.iter_mut().filter(|row| {
        row.user_id == user_id
            && row.session_id.as_deref() == Some(session_id)
            && row.id != device_id
    }) {
        row.session_id = None;
    }

    if status == DeviceStatus::Waiting
        && existing
            .as_ref()
            .is_none_or(|row| row.status != DeviceStatus::Waiting)
        && state
            .devices
            .iter()
            .filter(|row| row.user_id == user_id && row.status == DeviceStatus::Waiting)
            .count()
            >= MAX_WAITING_DEVICES
    {
        return Err(Refusal::conflict("Too many devices are waiting"));
    }

    let row = if let Some(index) = state
        .devices
        .iter()
        .position(|row| row.user_id == user_id && row.id == device_id)
    {
        let row = &mut state.devices[index];
        row.role = 1;
        row.sign_key = *sign_key.as_bytes();
        row.seal_key = *seal_key.as_bytes();
        row.consent = stored_consent;
        row.status = status;
        row.session_id = Some(session_id.to_owned());
        row.last_used_at = Some(now);
        row.clone()
    } else {
        let seq = state.next_seq();
        let row = DeviceRow {
            id: device_id.clone(),
            user_id: user_id.to_owned(),
            role: 1,
            sign_key: *sign_key.as_bytes(),
            seal_key: *seal_key.as_bytes(),
            consent: stored_consent,
            status,
            session_id: Some(session_id.to_owned()),
            last_used_at: Some(now),
            created_at: now,
            seq,
        };
        state.devices.push(row.clone());
        row
    };

    let waiting = stored_list.is_some()
        && status == DeviceStatus::Waiting
        && existing.as_ref().is_none_or(|old| {
            old.status != DeviceStatus::Waiting
                || old.session_id.as_deref() != Some(session_id)
                || old.consent.is_none()
        });
    drop(state);

    if waiting {
        inner.emit_to_user(
            user_id,
            "e2eeDeviceWaiting",
            json!({ "deviceId": device_id }),
        );
    }
    Ok(device_json(&row))
}

// ----- Lists -----------------------------------------------------------------------------------

struct DeviceState {
    role: u8,
    sign_key: [u8; 32],
    seal_key: [u8; 32],
    consent: Option<[u8; 64]>,
    status: DeviceStatus,
}

struct DeviceTransitions {
    added_device_ids: Vec<String>,
    removed_session_ids: Vec<String>,
    session_unknown: Vec<String>,
}

struct ListWriteOutcome {
    head: Head,
    changed: bool,
    added_device_ids: Vec<String>,
    removed_session_ids: Vec<String>,
    keep_only_session_id: Option<String>,
    session_unknown: Vec<String>,
}

fn unchanged_outcome(head: Head) -> ListWriteOutcome {
    ListWriteOutcome {
        head,
        changed: false,
        added_device_ids: Vec::new(),
        removed_session_ids: Vec::new(),
        keep_only_session_id: None,
        session_unknown: Vec::new(),
    }
}

fn set_after(after: &mut Vec<(String, DeviceState)>, id: String, state: DeviceState) {
    if let Some((_, current)) = after.iter_mut().find(|(current, _)| current == &id) {
        *current = state;
    } else {
        after.push((id, state));
    }
}

fn apply_entries(
    state: &mut E2ee,
    user_id: &str,
    entries: &[Vec<u8>],
    replacing: bool,
    now: Timestamp,
) -> Result<DeviceTransitions, Refusal> {
    let before: HashMap<String, DeviceRow> = state
        .devices
        .iter()
        .filter(|row| row.user_id == user_id)
        .map(|row| (row.id.clone(), row.clone()))
        .collect();
    let mut after: Vec<(String, DeviceState)> = Vec::new();
    let mut removed_session_ids: Vec<String> = Vec::new();
    let mut session_unknown: Vec<String> = Vec::new();

    for raw in entries {
        let parsed = parse_entry(raw);
        let sign = check_sign_key_bytes(&parsed.subject_sign, "sign key")?;
        let seal = check_seal_key_bytes(&parsed.subject_seal, "seal key")?;
        let id = device_id_text(&sign);
        let old = before.get(&id);
        let role = if parsed.role == 2 { 2 } else { 1 };
        let removed = parsed.kind == 3;
        let previous = after
            .iter()
            .find(|(current, _)| current == &id)
            .map(|(_, current)| current.consent)
            .unwrap_or(None);
        let consent = if removed {
            previous.or_else(|| old.and_then(|row| row.consent))
        } else {
            parsed.consent
        };
        set_after(
            &mut after,
            id.clone(),
            DeviceState {
                role,
                sign_key: *sign.as_bytes(),
                seal_key: *seal.as_bytes(),
                consent,
                status: if removed {
                    DeviceStatus::Removed
                } else {
                    DeviceStatus::Listed
                },
            },
        );
        if removed && role == 1 {
            if let Some(session_id) = old
                .and_then(|row| row.session_id.clone())
                .filter(|session_id| !session_id.is_empty())
            {
                removed_session_ids.push(session_id);
            } else if old.map(|row| row.status) != Some(DeviceStatus::Removed) {
                session_unknown.push(id);
            }
        }
    }

    let mut added_device_ids: Vec<String> = Vec::new();
    for (id, next) in &after {
        let old = before.get(id);
        if let Some(index) = state
            .devices
            .iter()
            .position(|row| row.user_id == user_id && &row.id == id)
        {
            let row = &mut state.devices[index];
            row.role = next.role;
            row.sign_key = next.sign_key;
            row.seal_key = next.seal_key;
            row.consent = next.consent;
            row.status = next.status;
        } else {
            let seq = state.next_seq();
            state.devices.push(DeviceRow {
                id: id.clone(),
                user_id: user_id.to_owned(),
                role: next.role,
                sign_key: next.sign_key,
                seal_key: next.seal_key,
                consent: next.consent,
                status: next.status,
                session_id: None,
                last_used_at: None,
                created_at: now,
                seq,
            });
        }
        if next.status == DeviceStatus::Listed
            && old.map(|row| row.status) != Some(DeviceStatus::Listed)
        {
            added_device_ids.push(id.clone());
        }
    }

    let removed_ids: Vec<String> = after
        .iter()
        .filter(|(_, next)| next.status == DeviceStatus::Removed)
        .map(|(id, _)| id.clone())
        .collect();
    if replacing {
        state.notes.retain(|row| row.user_id != user_id);
    } else if !removed_ids.is_empty() {
        state
            .notes
            .retain(|row| !(row.user_id == user_id && removed_ids.contains(&row.device_id)));
    }

    let after_ids: BTreeSet<String> = after.iter().map(|(id, _)| id.clone()).collect();
    if replacing {
        for row in state
            .devices
            .iter_mut()
            .filter(|row| row.user_id == user_id && !after_ids.contains(&row.id))
        {
            if matches!(row.status, DeviceStatus::Listed | DeviceStatus::Removed) {
                row.status = DeviceStatus::Replaced;
                row.consent = None;
            }
        }
    }
    let first_number = entries
        .first()
        .and_then(|raw| raw.get(10..14))
        .map(|bytes| u32::from_be_bytes(bytes.try_into().expect("4 bytes")));
    if first_number == Some(1) {
        for row in state
            .devices
            .iter_mut()
            .filter(|row| row.user_id == user_id && !after_ids.contains(&row.id))
        {
            if row.status == DeviceStatus::Waiting {
                row.consent = None;
            }
        }
    }

    Ok(DeviceTransitions {
        added_device_ids,
        removed_session_ids,
        session_unknown,
    })
}

fn list_changed(
    list: &List,
    transitions: DeviceTransitions,
    keep_only_session_id: Option<String>,
) -> ListWriteOutcome {
    ListWriteOutcome {
        head: list.head(),
        changed: true,
        added_device_ids: transitions.added_device_ids,
        removed_session_ids: transitions.removed_session_ids,
        keep_only_session_id,
        session_unknown: transitions.session_unknown,
    }
}

fn require_list_bytes(state: &E2ee, user_id: &str, added: usize) -> Result<(), Refusal> {
    let total: usize = state
        .lists
        .iter()
        .filter(|row| row.user_id == user_id)
        .map(|row| row.bytes.len())
        .sum();
    if total + added > MAX_ALL_LISTS_BYTES {
        Err(Refusal::lists_full())
    } else {
        Ok(())
    }
}

fn store_older_list(
    state: &mut E2ee,
    user_id: &str,
    session_id: &str,
    newest: &List,
    candidate: &List,
) -> Result<ListWriteOutcome, Refusal> {
    let listed = state.devices.iter().any(|row| {
        row.user_id == user_id
            && row.session_id.as_deref() == Some(session_id)
            && row.role == 1
            && row.status == DeviceStatus::Listed
    });
    if !listed {
        return Err(Refusal::list_conflict(
            user_id,
            newest.generation(),
            newest.head(),
        ));
    }

    if let Some(index) = state.row_for_generation(user_id, candidate.generation()) {
        let row = &state.lists[index];
        let shared = row.bytes.len().min(candidate.bytes().len());
        if row.bytes[..shared] != candidate.bytes()[..shared] {
            return Err(Refusal::list_conflict(user_id, row.generation, row.head()));
        }
        let added = candidate.bytes().len().saturating_sub(row.bytes.len());
        if added > 0 {
            require_list_bytes(state, user_id, added)?;
            let next = ListRow::from_list(user_id, candidate);
            state.lists[index] = next;
        }
        return Ok(unchanged_outcome(newest.head()));
    }

    let kept = state
        .lists
        .iter()
        .filter(|row| row.user_id == user_id)
        .count();
    if kept >= MAX_LISTS {
        return Err(Refusal::lists_full());
    }
    require_list_bytes(state, user_id, candidate.bytes().len())?;
    state.lists.push(ListRow::from_list(user_id, candidate));
    Ok(unchanged_outcome(newest.head()))
}

// ----- List restart proof ----------------------------------------------------------------------

fn verify_list_proof(
    inner: &Inner,
    user_id: &str,
    password: Option<&str>,
    oidc_flow: Option<&str>,
    proof_nonce: Option<&str>,
) -> Result<(), Refusal> {
    if oidc_flow.is_some() {
        if password.is_some() {
            return Err(Refusal::bad_request(
                "Send a password or oidcFlow, not both",
            ));
        }
        if proof_nonce.is_none_or(str::is_empty) {
            return Err(Refusal::bad_request("proofNonce is required with oidcFlow"));
        }
        // The fake has no provider approval store; a shaped flow is taken as recent.
        return Ok(());
    }
    let Some(password) = password else {
        return Err(Refusal::bad_request(
            "A new device list needs your password or a recent provider sign-in",
        ));
    };
    let accounts = lock(&inner.accounts);
    if accounts.public_settings.get("passwordSignIn") == Some(&json!(false)) {
        return Err(Refusal::new(
            403,
            "PASSWORD_SIGN_IN_OFF",
            "Password sign-in is turned off",
        ));
    }
    let right = accounts
        .credentials
        .values()
        .find(|credential| credential.user_id == user_id)
        .map_or(password != "wrong", |credential| {
            credential.password == password
        });
    drop(accounts);
    if right {
        Ok(())
    } else {
        Err(Refusal::forbidden("Wrong password"))
    }
}

pub(crate) struct CreateListInput<'a> {
    pub entries: &'a str,
    pub password: Option<&'a str>,
    pub oidc_flow: Option<&'a str>,
    pub proof_nonce: Option<&'a str>,
}

pub(crate) fn create_list(
    inner: &Inner,
    user_id: &str,
    session_id: &str,
    input: CreateListInput<'_>,
) -> Result<Value, Refusal> {
    let bytes = decode_base64url(input.entries, "entries")?;
    let user = user_id_bytes(user_id)?;
    let candidate = read_candidate_list(user, &bytes)?;
    let now = inner.now();
    let now_seconds = now.as_millisecond() / 1000;
    if i64::from(candidate.generation()) > now_seconds + GENERATION_AHEAD_SECONDS {
        return Err(Refusal::bad_request(
            "The list generation is more than a day ahead of the server clock",
        ));
    }

    let known = {
        let state = lock(&inner.e2ee);
        match state.newest_row(user_id).cloned() {
            Some(row) => Some(read_stored_list(user, &row.bytes)?),
            None => None,
        }
    };
    if let Some(known) = &known {
        let comparison = semaphore_e2ee::compare(known, &candidate)
            .map_err(|_| Refusal::bad_request("Not this user"))?;
        if matches!(
            comparison,
            semaphore_e2ee::Comparison::Same | semaphore_e2ee::Comparison::Shorter { .. }
        ) {
            return Ok(list_head_with_unknown(user_id, &known.head(), &[]));
        }
    }
    let needs_proof = known
        .as_ref()
        .is_some_and(|known| candidate.generation() > known.generation());
    if needs_proof {
        verify_list_proof(
            inner,
            user_id,
            input.password,
            input.oidc_flow,
            input.proof_nonce,
        )?;
    }

    let now = inner.now();
    let mut state = lock(&inner.e2ee);
    let stored_row = state.newest_row(user_id).cloned();
    let stored = match &stored_row {
        Some(row) => Some(read_stored_list(user, &row.bytes)?),
        None => None,
    };

    let (response, outcome) = if let Some(stored) = &stored
        && candidate.generation() < stored.generation()
    {
        let outcome = store_older_list(&mut state, user_id, session_id, stored, &candidate)?;
        (
            list_head_with_unknown(user_id, &outcome.head, &outcome.session_unknown),
            outcome,
        )
    } else if let Some(stored) = &stored {
        let comparison = semaphore_e2ee::compare(stored, &candidate)
            .map_err(|_| Refusal::bad_request("Not this user"))?;
        match comparison {
            semaphore_e2ee::Comparison::Same | semaphore_e2ee::Comparison::Shorter { .. } => {
                let outcome = unchanged_outcome(stored.head());
                (
                    list_head_with_unknown(user_id, &stored.head(), &[]),
                    outcome,
                )
            }
            semaphore_e2ee::Comparison::Longer => {
                let row = ListRow::from_list(user_id, &candidate);
                if let Some(index) = state.row_for_generation(user_id, stored.generation()) {
                    state.lists[index] = row;
                } else {
                    state.lists.push(row);
                }
                let entries = list_entries(&candidate, stored.number() + 1, candidate.number());
                let transitions = apply_entries(&mut state, user_id, &entries, false, now)?;
                let outcome = list_changed(&candidate, transitions, None);
                (
                    list_head_with_unknown(user_id, &candidate.head(), &outcome.session_unknown),
                    outcome,
                )
            }
            semaphore_e2ee::Comparison::StartedOver => {
                if !needs_proof {
                    return Err(Refusal::bad_request(
                        "A new device list needs your password or a recent provider sign-in",
                    ));
                }
                state.lists.push(ListRow::from_list(user_id, &candidate));
                let entries = all_entries(&candidate);
                let transitions = apply_entries(&mut state, user_id, &entries, true, now)?;
                let outcome = list_changed(&candidate, transitions, Some(session_id.to_owned()));
                (
                    list_head_with_unknown(user_id, &candidate.head(), &outcome.session_unknown),
                    outcome,
                )
            }
            semaphore_e2ee::Comparison::Fork | semaphore_e2ee::Comparison::Old => {
                return Err(Refusal::list_conflict(
                    user_id,
                    stored.generation(),
                    stored.head(),
                ));
            }
        }
    } else {
        state.lists.push(ListRow::from_list(user_id, &candidate));
        let entries = all_entries(&candidate);
        let transitions = apply_entries(&mut state, user_id, &entries, false, now)?;
        let outcome = list_changed(&candidate, transitions, None);
        (
            list_head_with_unknown(user_id, &candidate.head(), &outcome.session_unknown),
            outcome,
        )
    };
    drop(state);

    after_list_write(inner, user_id, &outcome);
    Ok(response)
}

// ----- Add entries -----------------------------------------------------------------------------

fn plan_entries(
    user: UserId,
    target_id: &str,
    stored: &List,
    generation: u32,
    from: u32,
    decoded: &[Vec<u8>],
) -> Result<Option<List>, Refusal> {
    let conflict = || Refusal::list_conflict(target_id, stored.generation(), stored.head());
    let stored_count = stored.number();
    if generation != stored.generation() || u64::from(from) > u64::from(stored_count) + 1 {
        return Err(conflict());
    }
    let overlap = if from <= stored_count {
        (decoded.len() as u64).min(u64::from(stored_count - from + 1)) as usize
    } else {
        0
    };
    for (offset, bytes) in decoded.iter().take(overlap).enumerate() {
        let expected = stored.entry(from + offset as u32).ok_or_else(conflict)?;
        if expected != bytes.as_slice() {
            return Err(conflict());
        }
    }
    if decoded.len() <= overlap {
        return Ok(None);
    }
    let mut whole = stored.bytes().to_vec();
    for bytes in &decoded[overlap..] {
        whole.extend_from_slice(bytes);
    }
    match List::read(user, &whole) {
        Ok(list) => Ok(Some(list)),
        Err(error) => {
            if error.outcome() == Outcome::Damaged && error.step() == 3 {
                Err(conflict())
            } else {
                Err(Refusal::bad_request(list_refusal_message(&error)))
            }
        }
    }
}

pub(crate) fn add_entries(
    inner: &Inner,
    caller_id: &str,
    target_id: &str,
    generation: u32,
    from: u32,
    entries: &[String],
) -> Result<Value, Refusal> {
    if caller_id != target_id && !shares_dm(inner, caller_id, target_id) {
        return Err(Refusal::not_found("No device list for this user"));
    }
    let mut decoded: Vec<Vec<u8>> = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        decoded.push(decode_base64url(entry, &format!("entries[{index}]"))?);
    }
    if !decoded.is_empty() && u64::from(from) > u64::from(u32::MAX) - decoded.len() as u64 + 1 {
        return Err(Refusal::bad_request("The entry numbers go past 32 bits"));
    }

    let target_user = user_id_bytes(target_id)?;
    let now = inner.now();
    let mut state = lock(&inner.e2ee);
    let stored_row = state
        .newest_row(target_id)
        .cloned()
        .ok_or_else(|| Refusal::not_found("No device list for this user"))?;
    let stored = read_stored_list(target_user, &stored_row.bytes)?;
    let planned = plan_entries(target_user, target_id, &stored, generation, from, &decoded)?;
    let Some(continued) = planned else {
        let head = stored.head();
        return Ok(if caller_id == target_id {
            list_head_with_unknown(target_id, &head, &[])
        } else {
            list_head_value(target_id, &head)
        });
    };

    let next_row = ListRow::from_list(target_id, &continued);
    if let Some(index) = state.row_for_generation(target_id, stored.generation()) {
        state.lists[index] = next_row;
    } else {
        state.lists.push(next_row);
    }
    let new_entries = list_entries(&continued, stored.number() + 1, continued.number());
    let transitions = apply_entries(&mut state, target_id, &new_entries, false, now)?;
    let outcome = list_changed(&continued, transitions, None);
    let head = continued.head();
    let response = if caller_id == target_id {
        list_head_with_unknown(target_id, &head, &outcome.session_unknown)
    } else {
        list_head_value(target_id, &head)
    };
    drop(state);

    after_list_write(inner, target_id, &outcome);
    Ok(response)
}

// ----- After a list write ----------------------------------------------------------------------

fn notify_list_changed(inner: &Inner, user_id: &str) {
    let mut rooms = vec![user_id.to_owned()];
    {
        let data = lock(&inner.data);
        for group in &data.social.dm_groups {
            if !group.members.iter().any(|member| member.user_id == user_id) {
                continue;
            }
            for member in &group.members {
                if !rooms.contains(&member.user_id) {
                    rooms.push(member.user_id.clone());
                }
            }
        }
    }
    inner.emit_to_users(&rooms, "e2eeListChanged", json!({ "userId": user_id }));
}

fn after_list_write(inner: &Inner, user_id: &str, outcome: &ListWriteOutcome) {
    if !outcome.changed {
        return;
    }

    let ended: Vec<(String, Vec<String>)> = {
        let mut accounts = lock(&inner.accounts);
        let now = inner.now();
        let mut ended: Vec<(String, Vec<String>)> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for session_id in &outcome.removed_session_ids {
            if let Some(tokens) = accounts.revoke_session_by_id(user_id, session_id)
                && seen.insert(session_id.clone())
            {
                ended.push((session_id.clone(), tokens));
            }
        }
        if let Some(keep) = &outcome.keep_only_session_id {
            for (session_id, tokens) in
                accounts.revoke_other_sessions(user_id, Some(keep.as_str()), now)
            {
                if seen.insert(session_id.clone()) {
                    ended.push((session_id, tokens));
                }
            }
        }
        ended
    };
    for (_, tokens) in &ended {
        inner.terminate_sockets(tokens, "SESSION_REVOKED");
    }
    for device_id in &outcome.added_device_ids {
        inner.emit_to_user(user_id, "e2eeDeviceAdded", json!({ "deviceId": device_id }));
    }
    notify_list_changed(inner, user_id);
}

// ----- Handover notes --------------------------------------------------------------------------

struct NoteAddEntry {
    role: Role,
    sign: SignKey,
    seal: SealKey,
    signer: SignKey,
}

fn find_note_add_entry(list: &List, receiver: DeviceId) -> Option<NoteAddEntry> {
    for number in 1..=list.number() {
        let raw = list.entry(number)?;
        if raw[3] != 2 {
            continue;
        }
        let sign = SignKey::new(raw[46..78].try_into().ok()?).ok()?;
        if device_id(&sign) != receiver {
            continue;
        }
        let seal = SealKey::new(raw[78..110].try_into().ok()?).ok()?;
        let signer = SignKey::new(raw[110..142].try_into().ok()?).ok()?;
        return Some(NoteAddEntry {
            role: if raw[4] == 2 {
                Role::Recovery
            } else {
                Role::App
            },
            sign,
            seal,
            signer,
        });
    }
    None
}

struct NoteOuter {
    user: [u8; 16],
    receiver: [u8; 16],
}

/// Reader steps 1 to 6 of the note whose secrets the server does not have. Step 5 (the
/// signature) has no public verifier in `semaphore-e2ee`, so it is not checked here.
fn read_note_outer(
    bytes: &[u8],
    list: &List,
    user: UserId,
    own: SignKey,
    own_seal: SealKey,
) -> Result<NoteOuter, Refusal> {
    let bad = || Refusal::bad_request("The handover note does not fit");
    let Some(&version) = bytes.first() else {
        return Err(bad());
    };
    if version != 1 {
        return Err(bad());
    }
    if bytes.len() < NOTE_OVERHEAD || bytes.len() > NOTE_OVERHEAD + NOTE_MAX_JSON {
        return Err(bad());
    }
    if bytes[81] != 1 {
        return Err(bad());
    }
    let user_bytes: [u8; 16] = bytes[1..17].try_into().expect("16 bytes");
    if user_bytes != *user.as_bytes() || list.user() != user {
        return Err(bad());
    }
    let receiver_bytes: [u8; 16] = bytes[17..33].try_into().expect("16 bytes");
    if receiver_bytes != *device_id(&own).as_bytes() {
        return Err(bad());
    }
    let entry_hash = Hash(bytes[49..81].try_into().expect("32 bytes"));
    let number = (1..=list.number())
        .find(|&number| list.hash_at(number) == Some(entry_hash))
        .ok_or_else(bad)?;
    let raw = list.entry(number).ok_or_else(bad)?;
    if raw[3] != 2 {
        return Err(bad());
    }
    let subject_sign =
        SignKey::new(raw[46..78].try_into().expect("32 bytes")).map_err(|_| bad())?;
    let subject_seal =
        SealKey::new(raw[78..110].try_into().expect("32 bytes")).map_err(|_| bad())?;
    if subject_sign != own || subject_seal != own_seal {
        return Err(bad());
    }
    let signer = SignKey::new(raw[110..142].try_into().expect("32 bytes")).map_err(|_| bad())?;
    let signing_device: [u8; 16] = bytes[33..49].try_into().expect("16 bytes");
    if signing_device != *device_id(&signer).as_bytes() {
        return Err(bad());
    }
    SealKey::new(bytes[82..114].try_into().expect("32 bytes")).map_err(|_| bad())?;
    Ok(NoteOuter {
        user: user_bytes,
        receiver: receiver_bytes,
    })
}

fn latest_session_device(state: &E2ee, user_id: &str, session_id: &str) -> Option<DeviceRow> {
    state
        .devices
        .iter()
        .filter(|row| row.user_id == user_id && row.session_id.as_deref() == Some(session_id))
        .max_by_key(|row| (row.created_at, row.seq))
        .cloned()
}

pub(crate) fn put_handover(
    inner: &Inner,
    user_id: &str,
    session_id: &str,
    requested_device_id: &str,
    note_b64: &str,
) -> Result<Value, Refusal> {
    let receiver_bytes_raw =
        uuid_bytes(requested_device_id).ok_or_else(|| Refusal::bad_request("Not a device"))?;
    let receiver_id = uuid_text(receiver_bytes_raw);
    let receiver = DeviceId::new(receiver_bytes_raw);
    let note_bytes = decode_base64url(note_b64, "note")?;
    let user = user_id_bytes(user_id)?;
    let now = inner.now();
    let mut state = lock(&inner.e2ee);

    let session_row = latest_session_device(&state, user_id, session_id).ok_or_else(|| {
        Refusal::bad_request("The session device is not an active app on the caller list")
    })?;
    if session_row.role != 1 || session_row.status != DeviceStatus::Listed {
        return Err(Refusal::bad_request(
            "The session device is not an active app on the caller list",
        ));
    }
    let list_row = state
        .newest_row(user_id)
        .cloned()
        .ok_or_else(|| Refusal::bad_request("No device list"))?;
    let list = read_stored_list(user, &list_row.bytes)?;
    let session_sign = SignKey::new(session_row.sign_key).map_err(|_| {
        Refusal::bad_request("The session device is not an active app on the caller list")
    })?;
    let listed = list.active().iter().any(|active| {
        active.role == Role::App
            && device_id_text(&active.sign) == session_row.id
            && active.sign == session_sign
    });
    if !listed {
        return Err(Refusal::bad_request(
            "The session device is not an active app on the caller list",
        ));
    }
    let receiver_active = list
        .active()
        .iter()
        .any(|active| device_id_text(&active.sign) == receiver_id);
    if !receiver_active {
        return Err(Refusal::bad_request(
            "The device is not active on the caller list",
        ));
    }
    let add = find_note_add_entry(&list, receiver)
        .filter(|add| add.role == Role::App)
        .ok_or_else(|| Refusal::bad_request("No add entry for this device"))?;
    if add.signer != session_sign {
        return Err(Refusal::bad_request("Another device added this device"));
    }
    let outer = read_note_outer(&note_bytes, &list, user, add.sign, add.seal)?;
    if outer.user != *user.as_bytes() || outer.receiver != *receiver.as_bytes() {
        return Err(Refusal::bad_request(
            "The handover note is for another device",
        ));
    }

    let response = if let Some(existing) = state
        .notes
        .iter()
        .find(|row| row.user_id == user_id && row.device_id == receiver_id)
    {
        if existing.note != note_bytes {
            return Err(Refusal::conflict(
                "A handover note is already stored for this device",
            ));
        }
        handover_json(existing)
    } else {
        let row = HandoverRow {
            user_id: user_id.to_owned(),
            device_id: receiver_id.clone(),
            note: note_bytes,
            created_at: now,
        };
        state.notes.push(row.clone());
        handover_json(&row)
    };
    drop(state);

    inner.emit_to_user(
        user_id,
        "e2eeDeviceAdded",
        json!({ "deviceId": receiver_id }),
    );
    Ok(response)
}

pub(crate) fn get_handover(
    inner: &Inner,
    user_id: &str,
    session_id: &str,
    requested_device_id: &str,
) -> Result<Value, Refusal> {
    let device_id_raw =
        uuid_bytes(requested_device_id).ok_or_else(|| Refusal::bad_request("Not a device"))?;
    let device_id = uuid_text(device_id_raw);
    let state = lock(&inner.e2ee);
    let session_row = latest_session_device(&state, user_id, session_id);
    if session_row.as_ref().map(|row| row.id.as_str()) != Some(device_id.as_str()) {
        return Err(Refusal::forbidden(
            "Only the current session device may read its handover note",
        ));
    }
    let row = state
        .notes
        .iter()
        .find(|row| row.user_id == user_id && row.device_id == device_id)
        .ok_or_else(|| Refusal::not_found("No handover note for this device"))?;
    Ok(handover_json(row))
}
