//! The handover note (2.8): what the device that got the tap tells the new one.
//!
//! | at | bytes | field |
//! |---:|---:|---|
//! | 0 | 1 | version, 1 |
//! | 1 | 16 | user id |
//! | 17 | 16 | receiving device id |
//! | 33 | 16 | signing device id |
//! | 49 | 32 | entry hash of the add entry of the receiving device |
//! | 81 | 1 | suite, 1 |
//! | 82 | 32 | `enc` |
//! | 114 | n + 16 | ciphertext |
//! | last | 64 | `Sign(handover; everything before)` |
//!
//! Sealed as in 2.4, with `aad` = bytes 0 to 81. A note has no on or off in it.

use crate::header::{PLACE_DM, check_place};
use crate::json;
use crate::seal::{hpke_open, hpke_seal};
use crate::{
    ChatId, DeviceId, Hash, List, Random, ReadError, Reason, SealSecret, SignKey, SigningKey,
    UserId, WriteError, device_id, label, verify,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const VERSION: u8 = 1;
const BODY_VERSION: u64 = 1;
const SUITE: u8 = 1;
const HEAD: usize = 82;
const SIGNATURE: usize = 64;
const OVERHEAD: usize = HEAD + 32 + 16 + SIGNATURE;
const MAX_JSON: usize = 60_000;

/// The newest record the writer knows of a chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteChat {
    pub chat: ChatId,
    pub number: u32,
    pub hash: Hash,
}

/// The newest head of one list of a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteList {
    pub generation: u32,
    pub number: u32,
    pub hash: Hash,
}

/// Every list of a person that the writer accepted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotePerson {
    pub user: UserId,
    pub lists: Vec<NoteList>,
}

/// What a note says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Handover {
    pub chats: Vec<NoteChat>,
    pub people: Vec<NotePerson>,
    /// How many chats did not fit, also in the notes this one is made from.
    pub left_out: u32,
}

#[derive(Serialize, Deserialize)]
struct WireChat {
    chat: ChatId,
    place: u8,
    number: u32,
    hash: Hash,
}

fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("strings and numbers serialize")
}

/// Add items to a JSON array while the whole stays within `room`, and give how many fit.
fn fill(out: &mut String, items: impl Iterator<Item = String>, room: &mut usize) -> usize {
    let mut fitted = 0;
    for (i, item) in items.enumerate() {
        let needed = item.len() + usize::from(i > 0);
        if needed > *room {
            break;
        }
        *room -= needed;
        if i > 0 {
            out.push(',');
        }
        out.push_str(&item);
        fitted += 1;
    }
    fitted
}

impl Handover {
    /// Chats first, then people in the order given (newest contact first), until full.
    /// `left_out` counts the chats that did not fit.
    fn to_json(&self) -> String {
        const OPEN: &str = r#"{"v":1,"chats":["#;
        const MIDDLE: &str = r#"],"people":["#;
        let tail = |count: u32| format!(r#"],"left_out":{count}}}"#);
        let mut room = MAX_JSON - OPEN.len() - MIDDLE.len() - tail(u32::MAX).len();
        let mut out = OPEN.to_owned();
        let chats = self.chats.iter().map(|chat| {
            json(&WireChat {
                chat: chat.chat,
                place: PLACE_DM,
                number: chat.number,
                hash: chat.hash,
            })
        });
        let cut = self.chats.len() - fill(&mut out, chats, &mut room);
        out.push_str(MIDDLE);
        if cut == 0 {
            fill(&mut out, self.people.iter().map(json), &mut room);
        }
        let cut = u32::try_from(cut).unwrap_or(u32::MAX);
        out.push_str(&tail(self.left_out.saturating_add(cut)));
        out
    }

    /// Steps 9 and 10: `v` first, then the shape.
    fn from_json(value: &Value) -> Result<Self, ReadError> {
        if value.get("v").and_then(Value::as_u64) != Some(BODY_VERSION) {
            return Err(ReadError::new(9, Reason::BodyVersion));
        }
        let shape = || ReadError::new(10, Reason::Json);
        // Serde would also read a struct from an array; other readers do not.
        let objects = |value: Option<&Value>| -> Result<Vec<Value>, ReadError> {
            let array = value.and_then(Value::as_array).ok_or_else(shape)?;
            if !array.iter().all(Value::is_object) {
                return Err(shape());
            }
            Ok(array.clone())
        };
        let left_out = value.get("left_out").and_then(Value::as_u64);
        let mut out = Self {
            left_out: left_out
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(shape)?,
            ..Self::default()
        };
        for chat in objects(value.get("chats"))? {
            let chat: WireChat = serde_json::from_value(chat).map_err(|_| shape())?;
            check_place(10, chat.place)?;
            out.chats.push(NoteChat {
                chat: chat.chat,
                number: chat.number,
                hash: chat.hash,
            });
        }
        for person in objects(value.get("people"))? {
            objects(person.get("lists"))?;
            out.people
                .push(serde_json::from_value(person).map_err(|_| shape())?);
        }
        Ok(out)
    }
}

/// Write the note to `receiver`, a device that `signer` added to `list`. What does not fit is left
/// out. Draws a new one-time key every time.
pub fn write_note(
    random: &mut dyn Random,
    signer: &SigningKey,
    list: &List,
    receiver: DeviceId,
    handover: &Handover,
) -> Result<Vec<u8>, WriteError> {
    let added = list.add_hash(receiver).and_then(|hash| {
        let (subject, by) = list.add_entry(hash)?;
        (by == signer.public()).then_some((hash, subject))
    });
    let Some((entry, subject)) = added else {
        return Err(WriteError::NotAdded);
    };
    let mut out = vec![VERSION];
    out.extend_from_slice(&list.user().0);
    out.extend_from_slice(&receiver.0);
    out.extend_from_slice(&signer.id().0);
    out.extend_from_slice(&entry.0);
    out.push(SUITE);
    let sealed = hpke_seal(
        random,
        &subject.seal,
        label::HANDOVER_BODY,
        &out,
        handover.to_json().as_bytes(),
    );
    out.extend_from_slice(&sealed);
    let signature = signer.sign_labeled(label::HANDOVER, &out);
    out.extend_from_slice(&signature);
    Ok(out)
}

/// What the new device knows about itself when it reads a note.
#[derive(Clone, Copy, Debug)]
pub struct NoteContext<'a> {
    /// Its own list, as accepted.
    pub list: &'a List,
    pub user: UserId,
    pub own: SignKey,
    pub secret: &'a SealSecret,
}

/// Read a note. The first good one wins; the caller ignores a later one.
pub fn read_note(bytes: &[u8], context: &NoteContext<'_>) -> Result<Handover, ReadError> {
    let refuse = |step, reason| Err(ReadError::new(step, reason));

    // Step 1: version, size, suite.
    match bytes.first() {
        None => return refuse(1, Reason::Size),
        Some(&VERSION) => {}
        Some(&other) => return refuse(1, Reason::Version(other)),
    }
    if !(OVERHEAD..=OVERHEAD + MAX_JSON).contains(&bytes.len()) {
        return refuse(1, Reason::Size);
    }
    if bytes[81] != SUITE {
        return refuse(1, Reason::Suite(bytes[81]));
    }
    let array16 = |at: usize| -> [u8; 16] { bytes[at..at + 16].try_into().expect("16 bytes") };

    // Step 2: it is for this user and this device.
    if UserId(array16(1)) != context.user
        || context.list.user() != context.user
        || DeviceId(array16(17)) != device_id(&context.own)
    {
        return refuse(2, Reason::Receiver);
    }

    // Step 3: the add entry is this device's own, on its own list.
    let entry = Hash(bytes[49..81].try_into().expect("32 bytes"));
    let Some((_, signer)) = context.list.add_entry(entry).filter(|(subject, _)| {
        subject.sign == context.own && subject.seal == context.secret.public()
    }) else {
        return refuse(3, Reason::AddEntry);
    };

    // Step 4: written by the device that signed that entry.
    if DeviceId(array16(33)) != device_id(&signer) {
        return refuse(4, Reason::SigningDevice);
    }

    // Step 5: the signature.
    let (signed, signature) = bytes.split_at(bytes.len() - SIGNATURE);
    verify(
        signer.as_bytes(),
        label::HANDOVER,
        signed,
        signature.try_into().expect("64 bytes"),
    )
    .map_err(|error| ReadError::new(5, Reason::Signature(error)))?;

    // Steps 6 and 7: `enc` passes the key rule, and it opens.
    let content = hpke_open(
        6,
        context.secret,
        signed[HEAD..HEAD + 32].try_into().expect("32 bytes"),
        label::HANDOVER_BODY,
        &signed[..HEAD],
        &signed[HEAD + 32..],
    )?;

    // Step 8: an object by the JSON rules.
    let value = json::object(&content).ok_or(ReadError::new(8, Reason::Json))?;
    Handover::from_json(&value)
}
