//! What the rules know of a list and a record: only what their readers passed. Made from the
//! checked types, or read from the shared cases.

use super::{Id, Mark};
use crate::{Kind, List, Record, RecordKind, Role, Switch};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn text<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(text)) => text,
        _ => unreachable!("ids and hashes are written as strings"),
    }
}

/// One entry of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryFact {
    pub hash: Mark,
    pub kind: Kind,
    pub role: Role,
    /// The subject's device id.
    pub device: Id,
    /// The subject's seal key.
    pub seal: Mark,
}

/// A list that passed its reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListFact {
    pub generation: u32,
    pub entries: Vec<EntryFact>,
}

/// The newest entry of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub generation: u32,
    pub number: u32,
    pub hash: Mark,
}

impl Head {
    /// Of a later generation, or longer in the same one.
    pub(super) fn after(&self, other: &Head) -> bool {
        (self.generation, self.number) > (other.generation, other.number)
    }
}

impl From<crate::Head> for Head {
    fn from(head: crate::Head) -> Self {
        Self {
            generation: head.generation,
            number: head.number,
            hash: text(&head.hash),
        }
    }
}

impl ListFact {
    pub fn of(list: &List) -> Self {
        let entries = (1..=list.number())
            .filter_map(|number| {
                let (kind, subject) = list.subject(number)?;
                Some(EntryFact {
                    hash: text(&list.hash_at(number)?),
                    kind,
                    role: subject.role,
                    device: text(&crate::device_id(&subject.sign)),
                    seal: text(&crate::Hash(*subject.seal.as_bytes())),
                })
            })
            .collect();
        Self {
            generation: list.generation(),
            entries,
        }
    }

    pub fn number(&self) -> u32 {
        self.entries.len() as u32
    }

    pub fn head(&self) -> Head {
        Head {
            generation: self.generation,
            number: self.number(),
            hash: self
                .entries
                .last()
                .map(|entry| entry.hash.clone())
                .unwrap_or_default(),
        }
    }

    /// Whether this list has that entry at that place.
    pub fn contains(&self, head: &Head) -> bool {
        self.generation == head.generation
            && (head.number as usize)
                .checked_sub(1)
                .and_then(|at| self.entries.get(at))
                .is_some_and(|entry| entry.hash == head.hash)
    }

    /// The devices active once entry `number` had been added: each with the entry that says how.
    pub fn active_at(&self, number: u32) -> Vec<&EntryFact> {
        let mut active = BTreeMap::new();
        for entry in self.entries.iter().take(number as usize) {
            if entry.kind == Kind::Remove {
                active.remove(&entry.device);
            } else {
                active.insert(&entry.device, entry);
            }
        }
        active.into_values().collect()
    }

    pub fn active(&self) -> Vec<&EntryFact> {
        self.active_at(self.number())
    }

    pub fn find_active(&self, device: &str) -> Option<&EntryFact> {
        self.active()
            .into_iter()
            .find(|entry| entry.device == device)
    }

    /// Whether any entry ever named this device.
    pub fn names(&self, device: &str) -> bool {
        self.entries.iter().any(|entry| entry.device == device)
    }
}

/// What a record says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Switching {
    On,
    Off,
    /// A kind this build does not know.
    Other,
}

/// A well formed record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordFact {
    pub number: u32,
    pub hash: Mark,
    pub kind: Switching,
    /// Signed by a device of my own.
    pub mine: bool,
    /// An "on" always counts; an "off" only if its device is active now.
    pub counts: bool,
    /// As stored, to hand back. The rules only carry it.
    #[serde(default)]
    pub bytes: String,
}

impl RecordFact {
    /// `signer` is the newest list accepted for the record's signer, `bytes` how the app
    /// stores it.
    pub fn of(record: &Record, me: crate::UserId, signer: &List, bytes: String) -> Self {
        Self {
            number: record.number(),
            hash: text(&record.hash()),
            kind: match record.kind() {
                RecordKind::On => Switching::On,
                RecordKind::Off => Switching::Off,
                RecordKind::Other(_) => Switching::Other,
            },
            mine: record.user() == me,
            counts: matches!(record.switch(signer), Some(Switch::On | Switch::Off)),
            bytes,
        }
    }
}
