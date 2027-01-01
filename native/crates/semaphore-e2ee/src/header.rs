//! The header of a sending key (2.3): who wrote it, for which chat, and for whom.
//!
//! | at | bytes | field |
//! |---:|---:|---|
//! | 0 | 1 | version, 1 |
//! | 1 | 1 | place: 1 DM (2 channel, 3 call: reserved) |
//! | 2 | 16 | chat id |
//! | 18 | 16 | writer's user id |
//! | 34 | 16 | writer's device id |
//! | 50 | 32 | key id |
//! | 82 | 4 | number of the chat's newest record, at least 1 |
//! | 86 | 32 | hash of that record |
//! | 118 | 2 | number of members |
//! | 120 | 56 × n | per member, sorted by id: user id ‖ head |
//! | then | 2 + x | extension |
//! | last | 64 | `Sign(sending key; everything before)` |

use crate::{
    ChatId, DeviceId, Hash, Head, List, Random, ReadError, Reason, Role, SendingKey, SignKey,
    SigningKey, UserId, WriteError, drawn, hash, label, verify,
};

const VERSION: u8 = 1;
pub(crate) const PLACE_DM: u8 = 1;
const FIXED: usize = 120;
const MEMBER: usize = 56;
pub(crate) const MAX_EXTENSION: usize = 2048;
const SIGNATURE: usize = 64;

/// Refuse every place but a DM: the reserved ones as too new.
pub(crate) fn check_place(step: u8, place: u8) -> Result<(), ReadError> {
    match place {
        PLACE_DM => Ok(()),
        2 | 3 => Err(ReadError::new(step, Reason::ReservedPlace(place))),
        _ => Err(ReadError::new(step, Reason::Place(place))),
    }
}

/// `key ref` = `H(header hash; the whole header)`: the name of a sending key everywhere else.
pub fn key_ref(header: &[u8]) -> Hash {
    hash(label::HEADER_HASH, header)
}

/// A person a key is for, with the head of their list as the writer knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    pub user: UserId,
    pub head: Head,
}

/// What the reader knows when it reads a header.
#[derive(Clone, Copy, Debug)]
pub struct HeaderContext<'a> {
    /// The key ref that was asked for.
    pub key_ref: Hash,
    /// The chat being read, its two people, and which of them is reading.
    pub chat: ChatId,
    pub people: [UserId; 2],
    pub me: UserId,
    /// Every list accepted for either person, also of earlier generations.
    pub lists: &'a [&'a List],
}

/// What a header's own bytes say, with its key ref: [`Header::read_outer`].
///
/// It vouches for nothing. No list is looked at and no signature is checked, so anyone can make
/// these bytes and name any writer in them. It is enough to open a sealed sending key and to seal
/// it again for a device. Who wrote a message is checked where the message is read, with
/// [`Header::read`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderOuter {
    key_ref: Hash,
    chat: ChatId,
    user: UserId,
    device: DeviceId,
    key_id: Hash,
    record: (u32, Hash),
    members: [Member; 2],
}

impl HeaderOuter {
    pub fn key_ref(&self) -> Hash {
        self.key_ref
    }

    pub fn chat(&self) -> ChatId {
        self.chat
    }

    /// The user the header names as its writer. Nothing vouches for it.
    pub fn user(&self) -> UserId {
        self.user
    }

    /// The device the header names as its writer. Nothing vouches for it.
    pub fn device(&self) -> DeviceId {
        self.device
    }

    pub fn key_id(&self) -> Hash {
        self.key_id
    }

    /// Number and hash of the newest record the header names.
    pub fn record(&self) -> (u32, Hash) {
        self.record
    }

    pub fn members(&self) -> &[Member; 2] {
        &self.members
    }

    /// The fields of bytes that passed [`shape`].
    fn new(bytes: &[u8], key_ref: Hash, record: (u32, Hash), members: [Member; 2]) -> Self {
        Self {
            key_ref,
            chat: ChatId(array(bytes, 2)),
            user: UserId(array(bytes, 18)),
            device: DeviceId(array(bytes, 34)),
            key_id: Hash(array(bytes, 50)),
            record,
            members,
        }
    }
}

/// A header that passed steps 1 to 7. Steps 8 and 9 refuse nothing: compare
/// [`Header::record`] and [`Header::members`] with what the app knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    outer: HeaderOuter,
    writer: SignKey,
    head_unknown: bool,
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    bytes[at..at + N].try_into().expect("size was checked")
}

/// Reader step 1: what the bytes alone must be. The members and the newest record they name.
fn shape(bytes: &[u8]) -> Result<(Vec<Member>, (u32, Hash)), ReadError> {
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
    check_place(1, bytes[1])?;
    let count = usize::from(u16::from_be_bytes(array(bytes, 118)));
    let extension_at = FIXED + MEMBER * count;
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
    let members: Vec<Member> = bytes[FIXED..extension_at]
        .as_chunks::<MEMBER>()
        .0
        .iter()
        .map(|raw| Member {
            user: UserId(array(raw, 0)),
            head: Head::from_bytes(&array(raw, 16)),
        })
        .collect();
    if members
        .windows(2)
        .any(|pair| pair[0].user.0 >= pair[1].user.0)
    {
        return refuse(1, Reason::Members);
    }
    let record = (u32::from_be_bytes(array(bytes, 82)), Hash(array(bytes, 86)));
    if record.0 == 0 {
        return refuse(1, Reason::RecordNumber);
    }
    Ok((members, record))
}

impl Header {
    /// Make a new sending key and its header. This is the only way to make either, so a key has
    /// exactly one header. The members are sorted here.
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        random: &mut dyn Random,
        writer: &SigningKey,
        user: UserId,
        chat: ChatId,
        record: (u32, Hash),
        mut members: [Member; 2],
        extension: &[u8],
    ) -> Result<(SendingKey, Vec<u8>), WriteError> {
        members.sort_by_key(|member| member.user.0);
        if members[0].user == members[1].user || !members.iter().any(|m| m.user == user) {
            return Err(WriteError::Members);
        }
        if record.0 == 0 {
            return Err(WriteError::RecordNumber);
        }
        if extension.len() > MAX_EXTENSION {
            return Err(WriteError::Extension);
        }
        let key = SendingKey::new(&drawn(random));
        let mut out = vec![VERSION, PLACE_DM];
        out.extend_from_slice(&chat.0);
        out.extend_from_slice(&user.0);
        out.extend_from_slice(&writer.id().0);
        out.extend_from_slice(&key.key_id().0);
        out.extend_from_slice(&record.0.to_be_bytes());
        out.extend_from_slice(&record.1.0);
        out.extend_from_slice(&(members.len() as u16).to_be_bytes());
        for member in &members {
            out.extend_from_slice(&member.user.0);
            out.extend_from_slice(&member.head.to_bytes());
        }
        out.extend_from_slice(&(extension.len() as u16).to_be_bytes());
        out.extend_from_slice(extension);
        let signature = writer.sign_labeled(label::SENDING_KEY, &out);
        out.extend_from_slice(&signature);
        Ok((key, out))
    }

    /// Read a header in the steps of 2.3.
    pub fn read(bytes: &[u8], context: &HeaderContext<'_>) -> Result<Self, ReadError> {
        Self::read_steps(bytes, context, false)
    }

    /// The shape of a header and what it names, for someone who has no checked writer to hold it
    /// against. Vouches for nothing about who wrote a message: see [`HeaderOuter`].
    pub fn read_outer(bytes: &[u8]) -> Result<HeaderOuter, ReadError> {
        let (members, record) = shape(bytes)?;
        let members = <[Member; 2]>::try_from(members)
            .map_err(|_| ReadError::new(3, Reason::Members))?;
        Ok(HeaderOuter::new(bytes, key_ref(bytes), record, members))
    }

    /// As [`Header::read`], but a header whose writer's own head is on no accepted list is
    /// returned too if its signature fits a device that an accepted list of the writer names:
    /// [`Header::head_unknown`] then says so. Such a header opens nothing.
    pub fn read_with_unknown_head(
        bytes: &[u8],
        context: &HeaderContext<'_>,
    ) -> Result<Self, ReadError> {
        Self::read_steps(bytes, context, true)
    }

    fn read_steps(
        bytes: &[u8],
        context: &HeaderContext<'_>,
        unknown_head: bool,
    ) -> Result<Self, ReadError> {
        let refuse = |step, reason| Err(ReadError::new(step, reason));

        // Step 1.
        let (members, record) = shape(bytes)?;

        // Step 2: it is the header that was asked for.
        let reference = key_ref(bytes);
        if reference != context.key_ref {
            return refuse(2, Reason::KeyRef);
        }

        // Step 3: the chat, and for a DM exactly its two people, the reader among them.
        let chat = ChatId(array(bytes, 2));
        if chat != context.chat {
            return refuse(3, Reason::Chat);
        }
        let Ok(members) = <[Member; 2]>::try_from(members) else {
            return refuse(3, Reason::Members);
        };
        if !members.iter().all(|m| context.people.contains(&m.user))
            || !members.iter().any(|m| m.user == context.me)
        {
            return refuse(3, Reason::Members);
        }

        // Step 4: the writer is a member.
        let user = UserId(array(bytes, 18));
        let Some(own) = members.iter().find(|m| m.user == user) else {
            return refuse(4, Reason::Writer);
        };

        // Step 5: the writer's own head is an entry of an accepted list.
        let head = own.head;
        let list = context.lists.iter().find(|list| {
            list.user() == user
                && list.generation() == head.generation
                && list.hash_at(head.number) == Some(head.hash)
        });

        // Step 6: at that entry the device is active, with the app role.
        let device = DeviceId(array(bytes, 34));
        let key = match list {
            Some(list) => {
                let Some(subject) = list
                    .active_at(head.number, device)
                    .filter(|subject| subject.role == Role::App)
                else {
                    return refuse(6, Reason::Device);
                };
                subject.sign
            }
            None => {
                let named = context
                    .lists
                    .iter()
                    .filter(|list| unknown_head && list.user() == user)
                    .find_map(|list| list.app_key(device));
                let Some(sign) = named else {
                    return refuse(5, Reason::ListUnknown(user));
                };
                sign
            }
        };

        // Step 7: the signature.
        let (signed, signature) = bytes.split_at(bytes.len() - SIGNATURE);
        verify(
            key.as_bytes(),
            label::SENDING_KEY,
            signed,
            signature.try_into().expect("64 bytes"),
        )
        .map_err(|error| ReadError::new(7, Reason::Signature(error)))?;

        Ok(Self {
            outer: HeaderOuter::new(bytes, reference, record, members),
            writer: key,
            head_unknown: list.is_none(),
        })
    }

    /// The writer's own head is on no accepted list: only [`Header::read_with_unknown_head`]
    /// returns such a header.
    pub fn head_unknown(&self) -> bool {
        self.head_unknown
    }

    pub fn key_ref(&self) -> Hash {
        self.outer.key_ref()
    }

    pub fn chat(&self) -> ChatId {
        self.outer.chat()
    }

    pub fn user(&self) -> UserId {
        self.outer.user()
    }

    pub fn device(&self) -> DeviceId {
        self.outer.device()
    }

    /// The part of the header that the outer reader gives.
    pub fn outer(&self) -> &HeaderOuter {
        &self.outer
    }

    /// The sign key of the writing device, as its list names it.
    pub fn writer(&self) -> SignKey {
        self.writer
    }

    pub fn key_id(&self) -> Hash {
        self.outer.key_id()
    }

    /// Number and hash of the newest record the writer knew.
    pub fn record(&self) -> (u32, Hash) {
        self.outer.record()
    }

    pub fn members(&self) -> &[Member; 2] {
        self.outer.members()
    }
}
