//! What the server checks of an encrypted chat (backend `e2ee-records.service.ts`,
//! `e2ee-keys.service.ts`'s `postKeys`, `posting/sealed-content.ts` and the edits of
//! `messages.service.ts`), over plain values and with the real readers.
//!
//! The fake server's routes use it, and `semaphore-core`'s in-memory test server includes this
//! file, so it depends on nothing of this crate. Each function takes what the server would have
//! read under its locks. Callers check membership and blocks first.

use ed25519_dalek::{Signature, VerifyingKey};
use semaphore_e2ee::{
    ChatId, Expected, Header, HeaderContext, List, MessageId, Outcome, Record, RecordContext,
    RecordKind, Role, SealedKind, SignKey, Switch, Unopened, UserId, base64url, device_id,
    read_message,
};

/// `E2EE_MAX_CHANGES_PER_DAY`, `E2EE_LAST_OFF_NUMBER`, `E2EE_MAX_RECORDS`.
pub const MAX_CHANGES_PER_DAY: usize = 20;
pub const LAST_OFF_NUMBER: u32 = 900;
pub const MAX_RECORDS: u32 = 1000;
pub const MAX_RECORDS_PER_REQUEST: usize = 200;
/// `E2EE_MAX_NEW_KEYS_PER_DAY`.
pub const MAX_NEW_KEYS_PER_DAY: usize = 100;
/// `SEALED_STAND_IN`: the one span of a sealed message.
pub const STAND_IN: &str = "Update Semaphore Chat to read this";
const DAY: i64 = 24 * 60 * 60;

/// A refusal, with the status and code the real server answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub status: u16,
    pub code: &'static str,
    pub message: &'static str,
    pub extra: Extra,
}

/// What a refusal's body carries beside the code. The records of `E2EE_CHANGE_STALE` and
/// `E2EE_SIGNER_UNKNOWN` are the caller's to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Extra {
    None,
    People(Vec<String>),
    Heads {
        heads: Vec<(String, Vec<u8>)>,
        record_number: u32,
    },
    Revision {
        sealed: Vec<u8>,
        revision: u32,
    },
}

pub const fn refused(status: u16, code: &'static str, message: &'static str) -> Refused {
    Refused {
        status,
        code,
        message,
        extra: Extra::None,
    }
}

const fn bad(message: &'static str) -> Refused {
    refused(400, "BAD_REQUEST", message)
}

pub const DAMAGED_MESSAGE: Refused = bad("This encrypted message is damaged");
pub const CHAT_ENCRYPTED: Refused = refused(
    403,
    "CHAT_ENCRYPTED",
    "This chat is encrypted. Update Semaphore Chat to write here.",
);
pub const SEALED_EDIT_ONLY: Refused =
    refused(403, "CHAT_ENCRYPTED", "Encrypted messages can't be edited.");
pub const NOT_ENCRYPTED: Refused = refused(403, "CHAT_NOT_ENCRYPTED", "This chat is not encrypted");
pub const MESSAGE_NOT_ENCRYPTED: Refused =
    refused(403, "CHAT_NOT_ENCRYPTED", "This message is not encrypted");
pub const DM_BLOCKED: Refused = refused(403, "DM_BLOCKED", "You can't message this person");
pub const NOT_ON_DEVICE: Refused = refused(
    400,
    "E2EE_SESSION_NOT_ON_DEVICE",
    "The session does not stand on a device of the caller list",
);
pub const READABLE_BESIDE_SEALED: Refused = refused(
    400,
    "VALIDATION_FAILED",
    "An encrypted message has no readable spans or pending attachments",
);
pub const NONCE_NOT_ID: Refused = refused(
    400,
    "VALIDATION_FAILED",
    "The clientNonce of an encrypted message is its id",
);
pub const ID_TAKEN: Refused = refused(409, "NONCE_CONFLICT", "This message id was already used");

fn people_not_ready(ids: Vec<String>) -> Refused {
    Refused {
        extra: Extra::People(ids),
        ..refused(
            409,
            "E2EE_PEOPLE_NOT_READY",
            "Not everyone in this chat can use encryption yet",
        )
    }
}

const CHANGE_STALE: Refused = refused(409, "E2EE_CHANGE_STALE", "This chat has other records");

/// A UUID's text as its 16 bytes.
fn id_bytes(text: &str) -> [u8; 16] {
    uuid::Uuid::parse_str(text).map_or([0; 16], uuid::Uuid::into_bytes)
}

fn id_text(bytes: [u8; 16]) -> String {
    uuid::Uuid::from_bytes(bytes).to_string()
}

pub fn device_text(sign: &SignKey) -> String {
    id_text(*device_id(sign).as_bytes())
}

/// One of the two people of a DM.
#[derive(Clone)]
pub struct Person {
    pub id: String,
    /// Every generation of their list, oldest first; empty without a list.
    pub lists: Vec<List>,
    /// An app device of theirs is listed.
    pub listed_app: bool,
    /// One was used within the last 14 days.
    pub used_lately: bool,
}

impl Person {
    fn newest(&self) -> Option<&List> {
        self.lists.last()
    }

    fn has_app(&self, device: &str) -> bool {
        self.newest().is_some_and(|list| {
            list.active()
                .iter()
                .any(|s| s.role == Role::App && device_text(&s.sign) == device)
        })
    }
}

/// One stored on/off record.
#[derive(Clone)]
pub struct Stored {
    pub record: Record,
    /// Whether the chat is encrypted after it.
    pub encrypted: bool,
    /// Who signed it.
    pub user: String,
    /// When it was stored, in seconds, and as `DmEncryptionDto::times` says it.
    pub at: i64,
    pub time: String,
}

/// The records of one DM.
#[derive(Clone, Default)]
pub struct Chat {
    pub records: Vec<Stored>,
}

impl Chat {
    pub fn encrypted(&self) -> bool {
        self.records.last().is_some_and(|r| r.encrypted)
    }

    pub fn ever_on(&self) -> bool {
        self.records
            .iter()
            .any(|r| r.record.kind() == RecordKind::On)
    }

    /// `records` and `times` of the first `shown` records, as `DmEncryptionDto` has them.
    pub fn dto(&self, shown: usize) -> (Vec<String>, Vec<String>) {
        self.records
            .iter()
            .take(shown)
            .map(|r| (base64url(r.record.bytes()), r.time.clone()))
            .unzip()
    }
}

/// `POST /direct-messages/{id}/encryption`.
pub struct RecordsPost<'a> {
    pub dm: &'a str,
    pub caller: &'a str,
    /// The DM's members, and whether the server calls it a group.
    pub people: &'a [Person],
    pub group: bool,
    /// The listed app device the caller's session stands on.
    pub session_device: Option<&'a str>,
    /// The instance setting.
    pub encrypted_dms: bool,
    pub blocked: bool,
    pub now: i64,
    pub time: &'a str,
}

/// Take records one by one. Those before the first refused one stay stored, and one that is
/// stored already counts as taken. Returns how many are new, and why the rest weren't taken.
pub fn post_records(
    chat: &mut Chat,
    post: &RecordsPost<'_>,
    records: &[Vec<u8>],
) -> (usize, Option<Refused>) {
    // Every record is long enough to name its signer and device, or none is taken.
    if records.iter().any(|bytes| bytes.len() < 87) {
        return (0, Some(bad("This record is damaged")));
    }
    let mut stored = 0;
    let refusal = records
        .iter()
        .try_for_each(|bytes| {
            stored += usize::from(post_record(chat, post, bytes, stored == 0)?);
            Ok::<(), Refused>(())
        })
        .err();
    (stored, refusal)
}

fn post_record(
    chat: &mut Chat,
    post: &RecordsPost<'_>,
    bytes: &[u8],
    first_new: bool,
) -> Result<bool, Refused> {
    if post.group || post.people.len() != 2 {
        return Err(people_not_ready(Vec::new()));
    }
    let number = u32::from_be_bytes(bytes[19..23].try_into().expect("4 bytes"));
    let place = (number as usize).checked_sub(1);
    if let Some(existing) = place.and_then(|at| chat.records.get(at)) {
        return if existing.record.bytes() == bytes {
            Ok(false)
        } else {
            Err(CHANGE_STALE)
        };
    }
    if number as usize != chat.records.len() + 1 {
        return Err(CHANGE_STALE);
    }
    if first_new {
        if post.blocked {
            return Err(DM_BLOCKED);
        }
        if post.session_device.is_none() {
            return Err(NOT_ON_DEVICE);
        }
    }
    let lists: Vec<&List> = post.people.iter().flat_map(|p| &p.lists).collect();
    let context = RecordContext {
        chat: ChatId::new(id_bytes(post.dm)),
        people: [
            UserId::new(id_bytes(&post.people[0].id)),
            UserId::new(id_bytes(&post.people[1].id)),
        ],
        previous: chat.records.last().map(|r| &r.record),
        lists: &lists,
    };
    let record = Record::read(bytes, &context).map_err(|error| match error.outcome() {
        Outcome::Waiting => refused(
            409,
            "E2EE_SIGNER_UNKNOWN",
            "A record is signed by a device on no list",
        ),
        _ if error.step == 2 => CHANGE_STALE,
        Outcome::TooNew => bad("This record uses a newer version of the format"),
        _ => bad("This record is damaged"),
    })?;
    if !matches!(record.kind(), RecordKind::On | RecordKind::Off) {
        return Err(bad("This kind of record is not supported yet"));
    }
    let off = record.kind() == RecordKind::Off;
    if record.number() > MAX_RECORDS || (off && record.number() > LAST_OFF_NUMBER) {
        return Err(refused(
            409,
            "E2EE_CHANGES_FULL",
            "This chat has too many encryption changes",
        ));
    }
    let signer = id_text(*record.user().as_bytes());
    // Handing back what the other person signed doesn't count.
    if signer == post.caller
        && chat
            .records
            .iter()
            .filter(|r| r.user == post.caller && r.at > post.now - DAY)
            .count()
            >= MAX_CHANGES_PER_DAY
    {
        return Err(refused(
            429,
            "E2EE_CHANGE_LIMIT",
            "Too many encryption changes in this chat today",
        ));
    }
    let encrypted = if off {
        // An "off" by a device that isn't active now changes nothing.
        let counts = post
            .people
            .iter()
            .find(|p| p.id == signer)
            .and_then(Person::newest)
            .is_some_and(|newest| record.switch(newest) == Some(Switch::Off));
        !counts && chat.encrypted()
    } else {
        let first = !chat.ever_on();
        if first && !post.encrypted_dms {
            return Err(refused(
                403,
                "E2EE_OFF",
                "Encrypted chats are off on this server",
            ));
        }
        // A record of this device may be a change made now; any other one may be handed back.
        let device = id_text(*record.device().as_bytes());
        let lately = first && signer == post.caller && post.session_device == Some(&device);
        let not_ready: Vec<String> = post
            .people
            .iter()
            .filter(|p| {
                p.lists.is_empty()
                    || !(lately && p.id == post.caller
                        || p.listed_app && (!lately || p.used_lately))
            })
            .map(|p| p.id.clone())
            .collect();
        if !not_ready.is_empty() {
            return Err(people_not_ready(not_ready));
        }
        true
    };
    chat.records.push(Stored {
        record,
        encrypted,
        user: signer,
        at: post.now,
        time: post.time.to_owned(),
    });
    Ok(true)
}

/// One stored sending key with its seals, each `(user, device, sealed key)`.
#[derive(Clone, Debug)]
pub struct Key {
    pub key_ref: String,
    pub dm: String,
    /// Who made it, and with which device.
    pub user: String,
    pub device: String,
    pub header: Vec<u8>,
    pub seals: Vec<(String, String, Vec<u8>)>,
    pub made: i64,
}

/// `POST /e2ee/keys`.
pub struct KeyPost<'a> {
    pub dm: &'a str,
    pub caller: &'a str,
    pub device: &'a str,
    pub people: &'a [Person],
    /// The device the caller's session stands on, and whether it is a listed app.
    pub session_row: Option<(&'a str, bool)>,
    pub header: &'a [u8],
    pub seals: &'a [(String, String, Vec<u8>)],
    pub now: i64,
}

fn key_stale(chat: &Chat, people: &[Person]) -> Refused {
    Refused {
        extra: Extra::Heads {
            heads: people
                .iter()
                .filter_map(|p| Some((p.id.clone(), p.newest()?.head().to_bytes().to_vec())))
                .collect(),
            record_number: chat.records.last().map_or(0, |r| r.record.number()),
        },
        ..refused(
            409,
            "E2EE_KEY_STALE",
            "This sending key names older heads or record",
        )
    }
}

/// The key to store, or `None` when it is stored already and nothing changes. `existing` is the
/// stored key of the same ref; `recent` counts this device's keys in this DM of the last day.
pub fn post_key(
    chat: &Chat,
    post: &KeyPost<'_>,
    existing: Option<&Key>,
    recent: usize,
) -> Result<(String, Option<Key>), Refused> {
    let not_active = bad("The device is not an active app on the caller list");
    match post.session_row {
        Some((device, true)) if device == post.device => {}
        Some((device, false)) if device == post.device => return Err(not_active),
        _ => return Err(NOT_ON_DEVICE),
    }
    if post.people.iter().any(|p| p.lists.is_empty()) {
        return Err(bad("Both people need a device list"));
    }
    let me = post.people.iter().find(|p| p.id == post.caller);
    if !me.is_some_and(|me| me.has_app(post.device)) {
        return Err(not_active);
    }
    let key_ref = semaphore_e2ee::key_ref(post.header);
    let text = base64url(key_ref.as_bytes());
    if let Some(have) = existing {
        let same = have.dm == post.dm
            && have.user == post.caller
            && have.device == post.device
            && have.header == post.header
            // A seal that is stored and sent has the same bytes; one deleted since is fine.
            && post.seals.iter().all(|(user, device, sealed)| {
                have.seals
                    .iter()
                    .find(|(u, d, _)| u == user && d == device)
                    .is_none_or(|(_, _, kept)| kept == sealed)
            });
        return if same {
            Ok((text, None))
        } else {
            Err(refused(409, "CONFLICT", "This key ref is already stored"))
        };
    }
    let lists: Vec<&List> = post.people.iter().filter_map(Person::newest).collect();
    let context = HeaderContext {
        key_ref,
        chat: ChatId::new(id_bytes(post.dm)),
        people: [
            UserId::new(id_bytes(&post.people[0].id)),
            UserId::new(id_bytes(&post.people[1].id)),
        ],
        me: UserId::new(id_bytes(post.caller)),
        lists: &lists,
    };
    let header = Header::read(post.header, &context).map_err(|error| match error.outcome() {
        Outcome::Waiting if error.step == 5 => key_stale(chat, post.people),
        Outcome::TooNew => bad("This header uses a newer version of the format"),
        _ => bad("This header is damaged"),
    })?;
    if id_text(*header.user().as_bytes()) != post.caller
        || id_text(*header.device().as_bytes()) != post.device
    {
        return Err(bad("The header is for another device"));
    }
    let heads_match = header.members().iter().all(|member| {
        let user = id_text(*member.user.as_bytes());
        lists
            .iter()
            .zip(post.people)
            .any(|(list, p)| p.id == user && member.head == list.head())
    });
    let record_matches = chat
        .records
        .last()
        .is_some_and(|r| header.record() == (r.record.number(), r.record.hash()));
    if !heads_match || !record_matches {
        return Err(key_stale(chat, post.people));
    }
    let expected: Vec<(String, String)> = post
        .people
        .iter()
        .zip(&lists)
        .flat_map(|(p, list)| {
            list.active()
                .iter()
                .map(|s| (p.id.clone(), device_text(&s.sign)))
                .collect::<Vec<_>>()
        })
        .collect();
    let mut seen: Vec<(&str, &str)> = Vec::new();
    for (user, device, _) in post.seals {
        if !expected.iter().any(|(u, d)| u == user && d == device) {
            return Err(bad("A seal is for a device that is not active"));
        }
        if seen.contains(&(user, device)) {
            return Err(bad("A seal is listed twice"));
        }
        seen.push((user, device));
    }
    if seen.len() != expected.len() {
        return Err(bad("A seal is missing for an active device"));
    }
    if recent >= MAX_NEW_KEYS_PER_DAY {
        return Err(refused(
            429,
            "RATE_LIMITED",
            "Too many new sending keys in this direct message today",
        ));
    }
    let key = Key {
        key_ref: text.clone(),
        dm: post.dm.to_owned(),
        user: post.caller.to_owned(),
        device: post.device.to_owned(),
        header: post.header.to_vec(),
        seals: post.seals.to_vec(),
        made: post.now,
    };
    Ok((text, Some(key)))
}

/// Sealed content, new or an edit, comes with no readable spans and no pending files.
pub fn nothing_readable(spans: bool, pending_files: bool) -> Result<(), Refused> {
    if spans || pending_files {
        Err(READABLE_BESIDE_SEALED)
    } else {
        Ok(())
    }
}

/// The id of a new sealed message, if its send carries nothing readable and no other nonce.
pub fn sealed_post(
    bytes: &[u8],
    spans: bool,
    pending_files: bool,
    nonce: Option<&str>,
) -> Result<String, Refused> {
    nothing_readable(spans, pending_files)?;
    let id = sealed_id(bytes)?;
    if nonce.is_some_and(|nonce| nonce.to_lowercase() != id) {
        return Err(NONCE_NOT_ID);
    }
    Ok(id)
}

/// The id a new sealed message carries: its row's id, and the send's clientNonce.
pub fn sealed_id(bytes: &[u8]) -> Result<String, Refused> {
    bytes
        .get(51..67)
        .map(|id| uuid::Uuid::from_slice(id).expect("16 bytes"))
        .filter(|id| id.get_version_num() == 4 && id.get_variant() == uuid::Variant::RFC4122)
        .map(|id| id.to_string())
        .ok_or(DAMAGED_MESSAGE)
}

/// The revision sealed bytes name, if they are long enough to name one.
fn named_revision(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(67..71)?.try_into().ok()?))
}

fn outer<'a>(
    bytes: &'a [u8],
    dm: &str,
    id: &str,
    author: &str,
    revision: u32,
) -> Result<Unopened<'a>, Refused> {
    let expected = Expected {
        kind: SealedKind::Message,
        chat: ChatId::new(id_bytes(dm)),
        message: MessageId::new(id_bytes(id)),
        revision,
        row_author: Some(UserId::new(id_bytes(author))),
        shown_author: None,
    };
    read_message(bytes, &expected).map_err(|error| match error.outcome() {
        Outcome::TooNew => bad("This message uses a newer version of the format"),
        _ => DAMAGED_MESSAGE,
    })
}

/// A sealed message or edit, under the post's locks.
pub struct Sealed<'a> {
    pub dm: &'a str,
    pub author: &'a str,
    /// The DM's members.
    pub people: &'a [Person],
    pub bytes: &'a [u8],
    /// The stored key the bytes name ([`Unopened::key_ref`]).
    pub key: Option<&'a Key>,
    /// The listed device the author's session stands on.
    pub session_device: Option<&'a str>,
}

/// The ref of the sending key sealed bytes name.
pub fn sealed_key_ref(bytes: &[u8]) -> String {
    base64url(bytes.get(71..103).unwrap_or_default())
}

/// Whether the message is signed by the app device of the author it names.
fn signed(sealed: &Sealed<'_>) -> bool {
    let Some(at) = sealed.bytes.len().checked_sub(64) else {
        return false;
    };
    let (body, signature) = sealed.bytes.split_at(at);
    let Some(device) = sealed.bytes.get(35..51) else {
        return false;
    };
    let device = id_text(device.try_into().expect("16 bytes"));
    let mut message = b"semaphore e2ee v1 message\0".to_vec();
    message.extend_from_slice(body);
    sealed
        .people
        .iter()
        .find(|p| p.id == sealed.author)
        .and_then(Person::newest)
        .and_then(|list| {
            list.active()
                .iter()
                .find(|s| s.role == Role::App && device_text(&s.sign) == device)
                .map(|s| *s.sign.as_bytes())
        })
        .and_then(|sign| VerifyingKey::from_bytes(&sign).ok())
        .is_some_and(|key| {
            let signature = Signature::from_bytes(signature.try_into().expect("64 bytes"));
            key.verify_strict(&message, &signature).is_ok()
        })
}

/// The chat has been encrypted, the key the message names is this chat's and this device's and
/// names the newest heads and record, and the session stands on that device.
fn key_current(chat: &Chat, sealed: &Sealed<'_>) -> Result<(), Refused> {
    if sealed.people.len() != 2 {
        return Err(people_not_ready(Vec::new()));
    }
    if !chat.ever_on() {
        return Err(NOT_ENCRYPTED);
    }
    let stale = || key_stale(chat, sealed.people);
    let device = sealed.bytes.get(35..51).map(|d| d.try_into().expect("16"));
    let key = sealed.key.filter(|key| {
        key.dm == sealed.dm
            && key.user == sealed.author
            && Some(key.device.as_str()) == device.map(id_text).as_deref()
    });
    let Some(key) = key else {
        return Err(stale());
    };
    let header = Header::read_outer(&key.header).map_err(|_| stale())?;
    let heads_as_named = header.members().iter().all(|member| {
        let user = id_text(*member.user.as_bytes());
        sealed
            .people
            .iter()
            .find(|p| p.id == user)
            .and_then(Person::newest)
            .is_some_and(|list| list.head() == member.head)
    });
    let record_as_named = chat
        .records
        .last()
        .is_some_and(|r| header.record() == (r.record.number(), r.record.hash()));
    if !heads_as_named || !record_as_named {
        return Err(stale());
    }
    if sealed.session_device != Some(key.device.as_str()) {
        return Err(NOT_ON_DEVICE);
    }
    if !signed(sealed) {
        return Err(DAMAGED_MESSAGE);
    }
    Ok(())
}

/// A new sealed message of `id` ([`sealed_id`]), at revision 0.
pub fn post_sealed(chat: &Chat, id: &str, sealed: &Sealed<'_>) -> Result<(), Refused> {
    outer(sealed.bytes, sealed.dm, id, sealed.author, 0)?;
    key_current(chat, sealed)
}

/// A sealed edit of the message that holds `stored` at `revision`. `Ok(None)` for a repeat of
/// the stored bytes, which changes nothing; else the new revision.
pub fn edit_sealed(
    chat: &Chat,
    id: &str,
    stored: &[u8],
    revision: u32,
    sealed: &Sealed<'_>,
) -> Result<Option<u32>, Refused> {
    if stored == sealed.bytes {
        return Ok(None);
    }
    // One that passes everything else and names another revision is stale.
    let next = revision + 1;
    let named = named_revision(sealed.bytes).unwrap_or(next);
    outer(sealed.bytes, sealed.dm, id, sealed.author, named)?;
    if named != next {
        return Err(Refused {
            extra: Extra::Revision {
                sealed: stored.to_vec(),
                revision,
            },
            ..refused(
                409,
                "E2EE_REVISION_STALE",
                "This encrypted message has another revision",
            )
        });
    }
    key_current(chat, sealed)?;
    Ok(Some(next))
}

/// A readable edit: never of a sealed message, nor of any message of a chat encrypted now.
pub fn edit_readable(chat: &Chat, sealed_message: bool) -> Result<(), Refused> {
    if sealed_message {
        Err(SEALED_EDIT_ONLY)
    } else if chat.encrypted() {
        Err(CHAT_ENCRYPTED)
    } else {
        Ok(())
    }
}

/// `extra` as the fields of an error body.
pub fn extra_fields(extra: &Extra) -> Vec<(&'static str, serde_json::Value)> {
    use serde_json::json;
    match extra {
        Extra::None => Vec::new(),
        Extra::People(ids) => vec![("userIds", json!(ids))],
        Extra::Heads {
            heads,
            record_number,
        } => {
            let heads: Vec<_> = heads
                .iter()
                .map(|(user, head)| json!({ "userId": user, "head": base64url(head) }))
                .collect();
            vec![
                ("heads", json!(heads)),
                ("recordNumber", json!(record_number)),
            ]
        }
        Extra::Revision { sealed, revision } => vec![
            ("sealed", json!(base64url(sealed))),
            ("revision", json!(revision)),
        ],
    }
}
