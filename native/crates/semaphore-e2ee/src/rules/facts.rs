//! What the rules know of a list, a record, a header, the note and a consent: only what their
//! readers passed. The fields are private and there is no other way to make one of these than the
//! constructors here.

use super::{Head, Id, List, Mark, Point, Record, RecordKind, Rest, State};
use crate::{ChatId, Kind, ReadError, RecordContext, Role, SealKey, SignKey, Subject, UserId};
use std::collections::BTreeMap;

/// An id or hash as it is written in JSON.
pub(crate) fn text<T: serde::Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(text)) => text,
        _ => unreachable!("ids and hashes are written as strings"),
    }
}

/// One entry of a list.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub hash: Mark,
    pub kind: Kind,
    pub role: Role,
    /// The subject's device id.
    pub device: Id,
    /// The subject's seal key.
    pub seal: Mark,
    /// The device that signed the entry.
    pub by: Id,
}

macro_rules! fact {
    ($(#[$doc:meta])* $name:ident($inner:ty)) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        #[cfg_attr(test, derive(serde::Deserialize, serde::Serialize))]
        pub struct $name(pub(crate) $inner);
    };
}

fact!(
    /// A list that passed its reader.
    ListFact(List)
);
fact!(
    /// A record that passed its reader, or one the state already holds.
    RecordFact(Record)
);
fact!(
    /// A header whose signature was checked with a key named on an accepted list.
    HeaderFact(HeaderData)
);
fact!(
    /// The handover note, read and checked.
    NoteFact(Note)
);
fact!(
    /// A consent to join a list, verified.
    ConsentFact(Consent)
);

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Deserialize, serde::Serialize))]
pub(crate) struct HeaderData {
    pub chat: Id,
    pub with: Id,
    pub user: Id,
    pub device: Id,
    /// Per member, the head of their list as the writer knows it.
    pub heads: BTreeMap<Id, Head>,
    pub record: Point,
}

/// What the handover note says, and what is written into one.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Note {
    /// Chat, the other person, the newest record.
    pub chats: Vec<(Id, Id, Point)>,
    /// Person, the head gone by, the heads of the other lists.
    pub people: Vec<(Id, Head, Vec<Head>)>,
    /// How many chats did not fit.
    pub left_out: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(crate) struct Consent {
    pub device: Id,
    /// The hash of entry 1 of the list consented to (not the list's identity).
    pub identity: Mark,
}

impl From<crate::Head> for Head {
    fn from(head: crate::Head) -> Self {
        Self {
            generation: head.generation.into(),
            number: head.number.into(),
            hash: text(&head.hash),
        }
    }
}

impl ListFact {
    pub fn of(list: &crate::List) -> Self {
        let entries = (1..=list.number())
            .filter_map(|number| {
                let (kind, subject) = list.subject(number)?;
                Some(Entry {
                    hash: text(&list.hash_at(number)?),
                    kind,
                    role: subject.role,
                    device: text(&crate::device_id(&subject.sign)),
                    seal: text(&crate::Hash(*subject.seal.as_bytes())),
                    by: text(&list.signer(number)?),
                })
            })
            .collect();
        Self(List {
            generation: list.generation().into(),
            entries,
        })
    }

    pub fn head(&self) -> Head {
        self.0.head()
    }
}

impl HeaderFact {
    /// `with` is the other person of the chat.
    pub fn of(header: &crate::Header, with: UserId) -> Self {
        let (number, hash) = header.record();
        Self(HeaderData {
            chat: text(&header.chat()),
            with: text(&with),
            user: text(&header.user()),
            device: text(&header.device()),
            heads: header
                .members()
                .iter()
                .map(|member| (text(&member.user), member.head.into()))
                .collect(),
            record: Point {
                number: number.into(),
                hash: text(&hash),
            },
        })
    }
}

impl NoteFact {
    /// `with` names the other person of a chat of the note, which the note itself does not say;
    /// a chat it does not know is kept with nobody named. The lists of a person are written
    /// newest last.
    pub fn of(note: &crate::Handover, me: UserId, with: impl Fn(ChatId) -> Option<UserId>) -> Self {
        let chats = note.chats.iter().map(|chat| {
            let point = Point {
                number: chat.number.into(),
                hash: text(&chat.hash),
            };
            let with = with(chat.chat).map(|with| text(&with));
            (text(&chat.chat), with, point)
        });
        let chats: Vec<_> = chats.collect();
        let head = |list: &crate::NoteList| Head {
            generation: list.generation.into(),
            number: list.number.into(),
            hash: text(&list.hash),
        };
        let people = note.people.iter().filter(|person| person.user != me);
        let mut fact = Self::from_parts(
            chats,
            people
                .filter_map(|person| {
                    let (newest, older) = person.lists.split_last()?;
                    Some((
                        text(&person.user),
                        head(newest),
                        older.iter().map(head).collect(),
                    ))
                })
                .collect(),
        );
        fact.0.left_out = note.left_out.into();
        fact
    }

    /// A note as the app makes it, when it may not know the other person of every chat.
    pub(super) fn from_parts(
        chats: Vec<(Id, Option<Id>, Point)>,
        people: Vec<(Id, Head, Vec<Head>)>,
    ) -> Self {
        let chats = chats
            .into_iter()
            .filter(|(_, with, _)| with.is_some() || !super::off("note_keeps_unknown_chats"))
            .map(|(chat, with, point)| (chat, with.unwrap_or_default(), point))
            .collect();
        Self(Note {
            chats,
            people,
            left_out: 0,
        })
    }
}

impl ConsentFact {
    /// The consent of the device with these keys to join `list`, signed over its identity.
    /// `None` if the list has no entry 1 or the signature does not fit. The fact holds the hash
    /// of entry 1, which is how the rules know the list.
    pub fn of(
        list: &crate::List,
        role: Role,
        sign: &SignKey,
        seal: &SealKey,
        consent: &[u8; 64],
    ) -> Option<Self> {
        let first = list.hash_at(1)?;
        crate::verify_consent(list.user(), list.identity(), role, sign, seal, consent).then(|| {
            Self(Consent {
                device: text(&crate::device_id(sign)),
                identity: text(&first),
            })
        })
    }
}

/// Read the server's records of a chat, from number 1, as far as they can be checked. The second
/// value is `None` only if that was all of them.
///
/// A record whose hash is at that place in the state is taken over as stored. Otherwise its
/// signer must be on one of the `served` lists: the accepted ones are asked first, then any other
/// the server gives now, also of an older generation. Such a list serves this check only.
pub fn read_records(
    state: &State,
    chat: ChatId,
    me: UserId,
    with: UserId,
    records: &[&[u8]],
    served: &[crate::List],
) -> (Vec<RecordFact>, Option<Rest>) {
    let accepted = |list: &crate::List| {
        let head = Head::from(list.head());
        state
            .people
            .get(&text(&list.user()))
            .is_some_and(|person| person.lists.iter().any(|ours| ours.contains(&head)))
    };
    let mut lists: Vec<&crate::List> = served.iter().collect();
    lists.sort_by_key(|list| !accepted(list));
    let context = RecordContext {
        chat,
        people: [me, with],
        previous: None,
        lists: &lists,
    };
    let stored = state.chats.get(&text(&chat));
    let mut chain = Vec::new();
    let mut expected = Some((1, crate::Hash([0; 32])));
    for bytes in records {
        let hash = crate::hash(crate::label::RECORD_HASH, bytes);
        let known = stored
            .and_then(|chat| chat.records.get(chain.len()))
            .filter(|record| record.hash == text(&hash));
        let fact = match known {
            Some(record) => record.clone(),
            None => match crate::Record::read_following(bytes, &context, expected) {
                Ok(record) => fact_of(&record, served),
                Err(error) => return (chain, Some(rest_of(&error))),
            },
        };
        expected = u32::try_from(fact.number)
            .ok()
            .and_then(|number| number.checked_add(1))
            .map(|number| (number, hash));
        chain.push(RecordFact(fact));
    }
    (chain, None)
}

fn rest_of(error: &ReadError) -> Rest {
    match error.outcome() {
        crate::Outcome::TooNew => Rest::TooNew,
        _ => Rest::Unchecked,
    }
}

fn fact_of(record: &crate::Record, served: &[crate::List]) -> Record {
    let device = record.device();
    let named = |list: &&crate::List| {
        list.user() == record.user()
            && (1..=list.number())
                .filter_map(|number| list.subject(number))
                .any(|(_, subject): (Kind, Subject)| crate::device_id(&subject.sign) == device)
    };
    Record {
        number: record.number().into(),
        hash: text(&record.hash()),
        kind: match record.kind() {
            crate::RecordKind::On => RecordKind::On,
            crate::RecordKind::Off => RecordKind::Off,
            crate::RecordKind::Other(_) => RecordKind::Other,
        },
        user: text(&record.user()),
        device: text(&device),
        generation: served
            .iter()
            .filter(named)
            .map(|list| u64::from(list.generation()))
            .max()
            .unwrap_or(0),
        bytes: crate::text::base64url(record.bytes()),
    }
}
