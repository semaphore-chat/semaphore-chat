//! A record that a chat was switched on or off (2.7).
//!
//! | at | bytes | field |
//! |---:|---:|---|
//! | 0 | 1 | version, 1 |
//! | 1 | 1 | kind: 1 on, 2 off (3 people added, 4 timer: reserved) |
//! | 2 | 1 | place, 1 |
//! | 3 | 16 | chat id |
//! | 19 | 4 | number, per chat, from 1 |
//! | 23 | 32 | hash of the record before; zeros in record 1 |
//! | 55 | 16 | signer's user id |
//! | 71 | 16 | signer's device id |
//! | 87 | 2 | number of members |
//! | 89 | 16 × n | on: all members, sorted. Off: none |
//! | then | 2 + x | extension |
//! | last | 64 | `Sign(chat change; everything before)` |

use crate::header::{MAX_EXTENSION, PLACE_DM, check_place};
use crate::{
    ChatId, DeviceId, Hash, List, ReadError, Reason, Role, SigningKey, UserId, WriteError, hash,
    label, verify,
};

const VERSION: u8 = 1;
const FIXED: usize = 89;
const SIGNATURE: usize = 64;

/// What kind of record it is. A kind this build does not know stays in the chain and changes
/// nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordKind {
    On,
    Off,
    Other(u8),
}

/// What a record switches the chat to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    On,
    Off,
}

/// What to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    On([UserId; 2]),
    Off,
}

/// What the reader knows when it reads a record.
#[derive(Clone, Copy, Debug)]
pub struct RecordContext<'a> {
    pub chat: ChatId,
    pub people: [UserId; 2],
    /// The record before this one in the chain being read, or `None` for the first.
    pub previous: Option<&'a Record>,
    /// Every list accepted for either person, also of earlier generations.
    pub lists: &'a [&'a List],
}

/// A well formed record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    kind: RecordKind,
    chat: ChatId,
    number: u32,
    user: UserId,
    device: DeviceId,
    hash: Hash,
    bytes: Vec<u8>,
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    bytes[at..at + N].try_into().expect("size was checked")
}

/// Number and previous hash of the record after `previous`.
fn following(previous: Option<&Record>) -> Option<(u32, Hash)> {
    match previous {
        None => Some((1, Hash([0; 32]))),
        Some(record) => Some((record.number.checked_add(1)?, record.hash)),
    }
}

impl Record {
    /// Read a record in the steps of 2.7.
    pub fn read(bytes: &[u8], context: &RecordContext<'_>) -> Result<Self, ReadError> {
        Self::read_following(bytes, context, following(context.previous))
    }

    /// As [`Record::read`], with the number and previous hash this record must have. The
    /// `previous` of the context is not looked at.
    pub(crate) fn read_following(
        bytes: &[u8],
        context: &RecordContext<'_>,
        expected: Option<(u32, Hash)>,
    ) -> Result<Self, ReadError> {
        let refuse = |step, reason| Err(ReadError::new(step, reason));

        // Step 1: version, size, place, extension, members sorted without repeats.
        match bytes.first() {
            None => return refuse(1, Reason::Size),
            Some(&VERSION) => {}
            Some(&other) => return refuse(1, Reason::Version(other)),
        }
        if bytes.len() < FIXED + 2 + SIGNATURE {
            return refuse(1, Reason::Size);
        }
        check_place(1, bytes[2])?;
        let count = usize::from(u16::from_be_bytes(array(bytes, 87)));
        let extension_at = FIXED + 16 * count;
        if bytes.len() < extension_at + 2 + SIGNATURE {
            return refuse(1, Reason::Size);
        }
        let extension = usize::from(u16::from_be_bytes(array(bytes, extension_at)));
        if extension > MAX_EXTENSION {
            return refuse(1, Reason::Extension);
        }
        if bytes.len() != extension_at + 2 + extension + SIGNATURE {
            return refuse(1, Reason::Size);
        }
        let members = bytes[FIXED..extension_at].as_chunks::<16>().0;
        if members.windows(2).any(|pair| pair[0] >= pair[1]) {
            return refuse(1, Reason::Members);
        }

        // Step 2: this chat, and the next link of its chain.
        let chat = ChatId(array(bytes, 3));
        if chat != context.chat {
            return refuse(2, Reason::Chat);
        }
        let number = u32::from_be_bytes(array(bytes, 19));
        if expected != Some((number, Hash(array(bytes, 23)))) {
            return refuse(2, Reason::Chain);
        }

        // Step 3: the signer is one of the two; kind and members fit.
        let user = UserId(array(bytes, 55));
        if !context.people.contains(&user) {
            return refuse(3, Reason::Writer);
        }
        let kind = match bytes[1] {
            1 => RecordKind::On,
            2 => RecordKind::Off,
            other => RecordKind::Other(other),
        };
        let fits = match kind {
            RecordKind::On => {
                let mut people = context.people.map(|user| user.0);
                people.sort_unstable();
                members == people.as_slice()
            }
            RecordKind::Off => members.is_empty(),
            RecordKind::Other(_) => true,
        };
        if !fits {
            return refuse(3, Reason::Members);
        }

        // Step 4: an app device on some accepted list of the signer. A device no list names may
        // be on one still to come; one the lists name in another role is refused for good.
        let device = DeviceId(array(bytes, 71));
        let lists = || context.lists.iter().filter(|list| list.user() == user);
        let Some(key) = lists().find_map(|list| list.app_key(device)) else {
            return if lists().any(|list| list.names(device)) {
                refuse(4, Reason::Device)
            } else {
                refuse(4, Reason::DeviceUnknown(user))
            };
        };

        // Step 5: the signature.
        let (signed, signature) = bytes.split_at(bytes.len() - SIGNATURE);
        verify(
            key.as_bytes(),
            label::CHAT_CHANGE,
            signed,
            signature.try_into().expect("64 bytes"),
        )
        .map_err(|error| ReadError::new(5, Reason::Signature(error)))?;

        Ok(Self {
            kind,
            chat,
            number,
            user,
            device,
            hash: hash(label::RECORD_HASH, bytes),
            bytes: bytes.to_vec(),
        })
    }

    /// Whether this record counts, and what it switches to. An "on" always does; an "off" only
    /// if its device is active now on `newest`, the newest list known for its signer; another
    /// kind never does.
    pub fn switch(&self, newest: &List) -> Option<Switch> {
        match self.kind {
            RecordKind::On => Some(Switch::On),
            RecordKind::Off => (newest.user() == self.user
                && newest.active().iter().any(|subject| {
                    subject.role == Role::App && crate::device_id(&subject.sign) == self.device
                }))
            .then_some(Switch::Off),
            RecordKind::Other(_) => None,
        }
    }

    pub fn kind(&self) -> RecordKind {
        self.kind
    }

    pub fn chat(&self) -> ChatId {
        self.chat
    }

    pub fn number(&self) -> u32 {
        self.number
    }

    /// The user who signed it.
    pub fn user(&self) -> UserId {
        self.user
    }

    pub fn device(&self) -> DeviceId {
        self.device
    }

    /// `H(record hash; the whole record)`.
    pub fn hash(&self) -> Hash {
        self.hash
    }

    /// As it is stored and handed back.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Write the record after `previous`.
pub fn write_record(
    writer: &SigningKey,
    user: UserId,
    chat: ChatId,
    previous: Option<&Record>,
    change: Change,
    extension: &[u8],
) -> Result<Vec<u8>, WriteError> {
    let (kind, members) = kind_of(user, change)?;
    if previous.is_some_and(|record| record.chat != chat) {
        return Err(WriteError::Chat);
    }
    let after = previous.map(|record| (record.number, record.hash));
    write(writer, user, chat, after, (kind, members), extension)
}

/// [`write_record`] after the record with this number and hash, for a writer that holds no more of
/// it than that.
pub fn write_record_after(
    writer: &SigningKey,
    user: UserId,
    chat: ChatId,
    after: Option<(u32, Hash)>,
    change: Change,
    extension: &[u8],
) -> Result<Vec<u8>, WriteError> {
    write(writer, user, chat, after, kind_of(user, change)?, extension)
}

/// The kind byte and the members a change is written with.
fn kind_of(user: UserId, change: Change) -> Result<(u8, Vec<UserId>), WriteError> {
    Ok(match change {
        Change::On(mut people) => {
            people.sort_by_key(|user| user.0);
            if people[0] == people[1] || !people.contains(&user) {
                return Err(WriteError::Members);
            }
            (1, people.to_vec())
        }
        Change::Off => (2, Vec::new()),
    })
}

fn write(
    writer: &SigningKey,
    user: UserId,
    chat: ChatId,
    after: Option<(u32, Hash)>,
    (kind, members): (u8, Vec<UserId>),
    extension: &[u8],
) -> Result<Vec<u8>, WriteError> {
    if extension.len() > MAX_EXTENSION {
        return Err(WriteError::Extension);
    }
    let (number, before) = match after {
        None => (1, Hash([0; 32])),
        Some((number, hash)) => (number.checked_add(1).ok_or(WriteError::RecordNumber)?, hash),
    };
    let mut out = vec![VERSION, kind, PLACE_DM];
    out.extend_from_slice(&chat.0);
    out.extend_from_slice(&number.to_be_bytes());
    out.extend_from_slice(&before.0);
    out.extend_from_slice(&user.0);
    out.extend_from_slice(&writer.id().0);
    out.extend_from_slice(&(members.len() as u16).to_be_bytes());
    for member in members {
        out.extend_from_slice(&member.0);
    }
    out.extend_from_slice(&(extension.len() as u16).to_be_bytes());
    out.extend_from_slice(extension);
    let signature = writer.sign_labeled(label::CHAT_CHANGE, &out);
    out.extend_from_slice(&signature);
    Ok(out)
}
