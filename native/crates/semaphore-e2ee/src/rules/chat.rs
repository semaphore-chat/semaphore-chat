//! 2.2 and 2.6: what a chat is, and what its records change.
//!
//! What a chat is, is computed from facts. Only a tap on this device makes a chat readable that
//! was ever shown to be encrypted, and every doubt ends at encrypted.

use super::cap;
use super::off;
use super::{
    Action, Answer, Chat, Id, MAX_RECORDS, Point, Record, RecordFact, RecordKind, Rest, State,
    Status, Tell, Turning,
};
use serde::Serialize;

/// What a chat is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Mode {
    Readable,
    Encrypted,
    /// Turned off by this device of this person, and this person has not answered here. Counts
    /// as encrypted for everything that is sent.
    Asked {
        user: Id,
        device: Id,
    },
}

impl Record {
    pub(super) fn point(&self) -> Point {
        Point {
            number: self.number,
            hash: self.hash.clone(),
        }
    }
}

impl Chat {
    pub(super) fn new(with: Id) -> Self {
        Self {
            with,
            records: Vec::new(),
            named: None,
            was_on: false,
            let_go: false,
            rest: None,
            turning: None,
        }
    }

    /// Whether the chain has that record at that place.
    pub(super) fn holds(&self, record: &Point) -> bool {
        usize::try_from(record.number)
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(|at| self.records.get(at))
            .is_some_and(|held| held.hash == record.hash)
    }

    pub(super) fn encrypt(&mut self) {
        self.was_on = true;
        self.let_go = false;
    }
}

impl State {
    pub(super) fn chat_entry(&mut self, chat: &str, with: &str) -> &mut Chat {
        let entry = self
            .chats
            .entry(chat.to_owned())
            .or_insert_with(|| Chat::new(with.to_owned()));
        // The note may name a chat before anything says who the other person is.
        if entry.with.is_empty() {
            entry.with = with.to_owned();
        }
        entry
    }

    /// Whether a record counts: an "on" always; an "off" only if its device is an active app
    /// device on the list gone by for its signer, of the record's generation, with nothing
    /// claimed for that person, and, for my own, while this device is listed.
    pub fn counts(&self, record: &Record) -> bool {
        match record.kind {
            RecordKind::On => true,
            RecordKind::Off => {
                let listed = record.user != self.own.user
                    || self.own.status == Status::Listed
                    || off("off_only_while_listed");
                self.people.get(&record.user).is_some_and(|person| {
                    !person.claimed()
                        && person.newest().is_some_and(|list| {
                            list.generation == record.generation && list.app_active(&record.device)
                        })
                }) && listed
            }
            RecordKind::Other => false,
        }
    }

    /// 2.2, `mode`.
    pub(super) fn mode_of(&self, chat: &Chat) -> Mode {
        if chat.let_go || !chat.was_on {
            return Mode::Readable;
        }
        if chat.named.is_some() || (chat.rest.is_some() && !off("rest_encrypts")) {
            return Mode::Encrypted;
        }
        match chat.records.iter().rev().find(|record| self.counts(record)) {
            Some(record) if record.kind == RecordKind::Off => Mode::Asked {
                user: record.user.clone(),
                device: record.device.clone(),
            },
            _ => Mode::Encrypted,
        }
    }

    pub fn mode(&self, chat: &str) -> Mode {
        self.chats
            .get(chat)
            .map_or(Mode::Readable, |chat| self.mode_of(chat))
    }

    /// 2.6, `Records`.
    pub(super) fn records(
        &mut self,
        id: Id,
        with: Id,
        chain: Vec<RecordFact>,
        mut rest: Option<Rest>,
    ) {
        let mut chain: Vec<Record> = chain.into_iter().map(|fact| fact.0).collect();
        self.chat_entry(&id, &with);
        let length = chain.len() as u64;
        self.drop_tasks(|action| match action {
            Action::FetchRecords { chat } => *chat == id,
            Action::HandBackRecords { chat, from } => *chat == id && *from != length,
            _ => false,
        });
        // Step 1.
        if chain.iter().zip(1u64..).any(|(r, n)| r.number != n) || chain.len() > cap(MAX_RECORDS) {
            chain.clear();
            rest = Some(Rest::Unchecked);
        }
        let Some(entry) = self.chats.get_mut(&id) else {
            return;
        };
        // Step 2.
        let held = entry.records.len();
        let fork = entry
            .records
            .iter()
            .zip(&chain)
            .any(|(ours, theirs)| ours.hash != theirs.hash);
        let short = chain.len() < held;
        let mut told = false;
        let mut hand_back = None;
        if fork || (short && rest.is_some()) {
            if rest.is_none() {
                entry.records = chain.clone();
                told = true;
            }
            entry.rest = rest;
            if off("fork_ends_let_go") {
                entry.was_on = true;
            } else {
                entry.encrypt();
            }
        } else {
            for record in chain.iter().skip(held) {
                entry.records.push(record.clone());
                if record.kind == RecordKind::On {
                    if off("on_ends_let_go") {
                        entry.was_on = true;
                    } else {
                        entry.encrypt();
                    }
                }
            }
            entry.rest = rest;
            if rest.is_some() && !off("rest_encrypts") {
                entry.encrypt();
            }
            hand_back = Some(short && !entry.turning.as_ref().is_some_and(|t| t.instead));
        }
        // Step 3.
        if entry
            .named
            .as_ref()
            .is_some_and(|named| named.number <= entry.records.len() as u64)
        {
            entry.named = None;
        }
        if told {
            self.tell(Tell::SettingsChanged { chat: id.clone() });
        }
        match hand_back {
            Some(true) => self.task(Action::HandBackRecords {
                chat: id.clone(),
                from: length,
            }),
            Some(false) => self.drop_tasks(
                |action| matches!(action, Action::HandBackRecords { chat, .. } if *chat == id),
            ),
            None => {}
        }
        // Step 4.
        self.pending_turn(&id, &chain, rest);
    }

    /// The table of the pending turn, judged on the server's chain, not on the one kept.
    fn pending_turn(&mut self, id: &str, chain: &[Record], rest: Option<Rest>) {
        let Some(turning) = self.chats.get(id).and_then(|chat| chat.turning.clone()) else {
            return;
        };
        let at = turning.after.as_ref().map_or(0, |after| {
            usize::try_from(after.number).unwrap_or(usize::MAX)
        });
        let last_is_on = chain
            .iter()
            .rev()
            .find(|record| record.kind != RecordKind::Other)
            .is_some_and(|record| record.kind == RecordKind::On);
        let again = Turning {
            after: chain.last().map(Record::point),
            ..turning.clone()
        };
        let mut failed = false;
        let turning_on = turning.on;
        let next = if chain.len() < at {
            if turning.instead && rest.is_none() {
                Some(Turning {
                    on: true,
                    instead: true,
                    ..again
                })
            } else {
                Some(turning)
            }
        } else if at > 0
            && turning
                .after
                .as_ref()
                .is_some_and(|after| chain[at - 1].hash != after.hash)
        {
            if turning.on {
                (!last_is_on || rest.is_some()).then_some(again)
            } else {
                failed = true;
                None
            }
        } else if chain.len() == at {
            Some(turning)
        } else if turning.on {
            if last_is_on {
                None
            } else if rest.is_none() {
                Some(again)
            } else {
                Some(turning)
            }
        } else {
            let record = &chain[at];
            let by_this_device = (off("only_this_devices_turn")
                || record.user == self.own.user && record.device == self.own.device)
                && record.kind == RecordKind::Off;
            let on_after = chain[at..].iter().any(|r| r.kind == RecordKind::On);
            if let Some(chat) = self.chats.get_mut(id) {
                if by_this_device && rest.is_none() && !on_after {
                    chat.let_go = true;
                    chat.named = None;
                } else {
                    failed = self
                        .chats
                        .get(id)
                        .is_some_and(|chat| self.mode_of(chat) == Mode::Encrypted);
                }
            }
            None
        };
        if let Some(chat) = self.chats.get_mut(id) {
            // Done means on, also when the chain kept here is not the server's.
            if turning_on && next.is_none() && !off("turn_on_done_is_on") {
                chat.was_on = true;
                chat.let_go = false;
            }
            chat.turning = next;
        }
        if failed {
            self.tell(Tell::CouldNotTurnOff {
                chat: id.to_owned(),
            });
        }
    }

    /// 2.6, `TapTurn`. "Turn it on" is kept whatever this device's state is, and holds the chat
    /// until it can be signed.
    pub(super) fn tap_turn(&mut self, chat: Id, with: Id, on: bool) {
        self.chat_entry(&chat, &with);
        let kept = on && !off("turn_on_always_kept");
        if !kept && !self.readable_keys() || !on && self.mode(&chat) != Mode::Encrypted {
            return;
        }
        if let Some(entry) = self.chats.get_mut(&chat) {
            entry.turning = Some(Turning {
                on,
                after: entry.records.last().map(Record::point),
                instead: false,
            });
        }
    }

    /// 2.6, `TapWriteReadable`: only for what was on the screen: the question about `record`,
    /// or, without one, "Finishing setup".
    pub(super) fn tap_write_readable(
        &mut self,
        chat: Id,
        with: Id,
        record: Option<Point>,
    ) -> Answer {
        self.chat_entry(&chat, &with);
        let asked = matches!(self.mode(&chat), Mode::Asked { .. });
        let answers = self.chats.get(&chat).is_some_and(|entry| match record {
            Some(record) => {
                asked
                    && (off("tap_carries_record")
                        || entry.records.last().map(Record::point) == Some(record))
            }
            None => self.finishing_of(entry),
        });
        // A screen from before "Turn on" was tapped does not take it back.
        if let Some(entry) = self.chats.get_mut(&chat)
            && answers
            && (!entry.turning.as_ref().is_some_and(|turning| turning.on)
                || off("stale_while_turning_on"))
        {
            entry.let_go = true;
            entry.turning = None;
            return Answer::None;
        }
        self.task(Action::FetchRecords { chat });
        Answer::Stale
    }
}
