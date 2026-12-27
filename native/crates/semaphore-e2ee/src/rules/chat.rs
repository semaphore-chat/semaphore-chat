//! On and off: what a chat is, from its records and what this device remembers.
//!
//! An app never goes from encrypted to readable without a tap by its own person: theirs on this
//! device, or an "off" one of their own devices signed. Every doubt ends at encrypted.

use super::{Action, Mark, RecordFact, Switching};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Never on, or this person let it go back.
    #[default]
    Readable,
    Encrypted,
    /// The other person turned it off and this one has not answered. Counts as encrypted for
    /// everything that is sent.
    Asked,
}

/// A record by number and hash.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Point {
    pub number: u32,
    pub hash: Mark,
}

/// Something about one chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatEvent {
    /// The server's records, from number 1, as far as they are well formed. `sound` is false if
    /// the server has more that are not.
    Records {
        chain: Vec<RecordFact>,
        sound: bool,
    },
    /// A header that passed its reader names this record.
    Header {
        record: Point,
    },
    /// A send was refused with `CHAT_ENCRYPTED`.
    RefusedEncrypted,
    /// The server says "off" or "never on" and shows no record.
    ServerSaysOff,
    /// From the handover note: the newest record the other device knew.
    Floor {
        record: Point,
    },
    /// "Write without encryption".
    TapWriteReadable,
    /// "Turn it on", or "Turn it back on".
    TapTurnOn,
    TapTurnOff,
}

/// What this device remembers of one chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    /// The other person.
    pub with: String,
    #[serde(default)]
    pub mode: Mode,
    /// Every record accepted, from number 1.
    #[serde(default)]
    pub records: Vec<RecordFact>,
    /// From the handover note, until the records reach it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<Point>,
    /// The highest record a header named and the records do not reach yet. Until they do, no
    /// "off" makes the chat readable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<Point>,
    /// The number of the last "on" ever taken, on any branch. An "off" numbered no higher is
    /// an old one shown again and changes nothing.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub on_number: u32,
    /// Records a header named that were not in the chain: acted on once, so an old message that
    /// names one does nothing again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub noted: Vec<Point>,
    /// Records of chains left behind at a fork. One shown again does nothing: an old "off" that
    /// comes back does not switch the chat off a second time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<Point>,
}

fn is_zero(number: &u32) -> bool {
    *number == 0
}

fn point(record: &RecordFact) -> Point {
    Point {
        number: record.number,
        hash: record.hash.clone(),
    }
}

impl Chat {
    pub(super) fn new(with: String) -> Self {
        Self {
            with,
            mode: Mode::Readable,
            records: Vec::new(),
            floor: None,
            behind: None,
            on_number: 0,
            noted: Vec::new(),
            left: Vec::new(),
        }
    }

    /// Nothing may be sent either way: the handover note knows of records the server does not
    /// show, and as far as this device knows the chat is readable.
    pub fn unchecked(&self) -> bool {
        self.floor.is_some() && self.mode == Mode::Readable
    }

    fn has(&self, record: &Point) -> bool {
        (record.number as usize)
            .checked_sub(1)
            .and_then(|at| self.records.get(at))
            .is_some_and(|own| own.hash == record.hash)
    }

    fn encrypt(&mut self, chat: &str, out: &mut Vec<Action>) {
        match self.mode {
            Mode::Readable => out.push(Action::Line { chat: chat.into() }),
            Mode::Asked => out.push(Action::DropQuestion { chat: chat.into() }),
            Mode::Encrypted => {}
        }
        self.mode = Mode::Encrypted;
    }

    /// Take the next record of the chain.
    fn take(&mut self, chat: &str, record: RecordFact, out: &mut Vec<Action>) {
        let number = record.number;
        let (kind, mine, counts) = (record.kind, record.mine, record.counts);
        let again = self.left.contains(&point(&record));
        let hash = record.hash.clone();
        self.records.push(record);
        if let Some(behind) = &self.behind
            && number >= behind.number
        {
            let other = number == behind.number && hash != behind.hash;
            self.behind = None;
            if other {
                self.encrypt(chat, out);
                return;
            }
        }
        if !counts {
            return;
        }
        match kind {
            Switching::On => {
                self.on_number = self.on_number.max(number);
                self.encrypt(chat, out);
            }
            Switching::Off if again || number <= self.on_number => {}
            Switching::Off if mine => {
                if self.behind.is_none() {
                    if self.mode == Mode::Asked {
                        out.push(Action::DropQuestion { chat: chat.into() });
                    }
                    self.mode = Mode::Readable;
                }
            }
            Switching::Off => {
                if self.mode == Mode::Encrypted {
                    self.mode = Mode::Asked;
                    out.push(Action::AskTurnedOff { chat: chat.into() });
                }
            }
            Switching::Other => {}
        }
    }

    fn records(&mut self, chat: &str, chain: Vec<RecordFact>, sound: bool, out: &mut Vec<Action>) {
        // A chain is numbered from 1 without a gap; anything else is not one.
        if chain
            .iter()
            .zip(1u32..)
            .any(|(record, number)| record.number != number)
        {
            out.push(Action::Log {
                reason: "records out of order".into(),
            });
            return;
        }
        let shared = self.records.len().min(chain.len());
        let fork = self
            .records
            .iter()
            .zip(&chain)
            .any(|(own, server)| own.hash != server.hash);
        if !fork {
            if chain.len() < self.records.len() {
                out.push(Action::HandBackRecords {
                    chat: chat.into(),
                    records: self.records[shared..]
                        .iter()
                        .map(|record| record.bytes.clone())
                        .collect(),
                });
            }
            for record in chain.into_iter().skip(shared) {
                self.take(chat, record, out);
            }
        } else if sound {
            let abandoned: Vec<Point> = self.records.iter().map(point).collect();
            self.left.extend(abandoned);
            let on = chain
                .iter()
                .filter(|record| record.kind == Switching::On && record.counts)
                .map(|record| record.number)
                .max();
            self.on_number = self.on_number.max(on.unwrap_or(0));
            self.records = chain;
            if let Some(behind) = &self.behind
                && self.records.len() >= behind.number as usize
            {
                self.behind = None;
            }
            self.encrypt(chat, out);
        } else {
            out.push(Action::Log {
                reason: "a forked chain that is not well formed".into(),
            });
            self.encrypt(chat, out);
        }
        self.check_floor(chat, out);
    }

    /// Met, the floor is forgotten. A chain with another record at that number forked from what
    /// the other device saw: encrypted, as after any fork.
    fn check_floor(&mut self, chat: &str, out: &mut Vec<Action>) {
        let Some(floor) = self.floor.clone() else {
            return;
        };
        if self.records.len() < floor.number as usize {
            return;
        }
        self.floor = None;
        if !self.has(&floor) {
            self.encrypt(chat, out);
        }
    }

    pub(super) fn apply(&mut self, chat: &str, event: ChatEvent, out: &mut Vec<Action>) {
        match event {
            ChatEvent::Records { chain, sound } => self.records(chat, chain, sound, out),
            ChatEvent::Header { record } => {
                if self.has(&record) || self.left.contains(&record) {
                    return;
                }
                let higher = record.number as usize > self.records.len();
                if !self.noted.contains(&record) {
                    self.noted.push(record.clone());
                    if higher
                        && self
                            .behind
                            .as_ref()
                            .is_none_or(|b| b.number < record.number)
                    {
                        self.behind = Some(record);
                    }
                    if self.mode == Mode::Readable {
                        self.encrypt(chat, out);
                    }
                    out.push(Action::FetchRecords { chat: chat.into() });
                } else if higher {
                    out.push(Action::FetchRecords { chat: chat.into() });
                }
            }
            ChatEvent::RefusedEncrypted => {
                out.push(Action::FetchRecords { chat: chat.into() });
            }
            ChatEvent::ServerSaysOff => {
                if !self.records.is_empty() {
                    out.push(Action::Log {
                        reason: "the server says off and shows no record".into(),
                    });
                }
            }
            ChatEvent::Floor { record } => {
                self.floor = Some(record);
                self.check_floor(chat, out);
                if self.floor.is_some() {
                    out.push(Action::FetchRecords { chat: chat.into() });
                }
            }
            ChatEvent::TapWriteReadable => {
                if self.mode == Mode::Asked {
                    self.mode = Mode::Readable;
                }
            }
            ChatEvent::TapTurnOn => {
                out.push(Action::SignRecord {
                    chat: chat.into(),
                    on: true,
                    after: self.records.last().map(point),
                });
                if self.mode == Mode::Asked {
                    self.mode = Mode::Encrypted;
                }
            }
            ChatEvent::TapTurnOff => {
                if self.mode == Mode::Encrypted {
                    out.push(Action::SignRecord {
                        chat: chat.into(),
                        on: false,
                        after: self.records.last().map(point),
                    });
                }
            }
        }
    }
}
