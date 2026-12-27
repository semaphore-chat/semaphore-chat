//! The one gate every send goes through, the keys it uses, who a key may be sealed to, and what
//! is shown for a sealed row.

use super::{Action, BAD_SEAL_TRIES, Head, Id, Mark, Mode, Point, State, Status};
use crate::Role;
use serde::{Deserialize, Serialize};

/// The most messages, edits and reactions one key encrypts.
pub const KEY_USES: u32 = 5000;
/// How long a key is used: 30 days, in seconds.
pub const KEY_SECONDS: u64 = 30 * 24 * 60 * 60;
/// How often a send refused as stale is tried before the person is told.
pub const STALE_ROUNDS: u8 = 3;

/// A message, edit or reaction that waits. Its content is kept by the app, as written; a sealed
/// form is made only after the gate said so.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub chat: Id,
    /// The chat counted as encrypted when the person pressed Send.
    pub encrypted_when_written: bool,
    /// How often each member had started over then.
    pub seen_restarts: Vec<(Id, u32)>,
    #[serde(default)]
    pub rounds: u8,
}

/// The sending key this device made last for a chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyUse {
    pub key: Mark,
    pub record: Point,
    pub heads: Vec<(Id, Head)>,
    pub uses: u32,
    pub made_at: u64,
    #[serde(default)]
    pub stale: bool,
}

impl KeyUse {
    pub(super) fn new(key: Mark, record: Point, heads: Vec<(Id, Head)>, made_at: u64) -> Self {
        Self {
            key,
            record,
            heads,
            // The message it was made for.
            uses: 1,
            made_at,
            stale: false,
        }
    }
}

/// Why nothing is sent now. The draft stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Blocked {
    /// There is no such draft.
    NoDraft,
    /// "Couldn't check this chat's encryption."
    Unchecked,
    /// The secret store can't be read.
    NoKeys,
    Waiting,
    Stopped,
    Removed,
    /// "Not sent. Anna started over on new devices.", with "Send".
    StartedOver {
        user: Id,
    },
    /// "Couldn't send. Anna's devices are being checked."
    Checking {
        user: Id,
    },
    /// No record is here to name: fetch them.
    NoRecord,
    /// No list is here for this person: fetch it.
    NoList {
        user: Id,
    },
}

/// What to seal with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "key", rename_all = "snake_case")]
pub enum KeyPlan {
    /// The key made before.
    Use { reference: Mark },
    /// A new one, with this record and these heads in its header and a seal for each of these
    /// devices. Then [`super::Event::KeyMade`].
    Make {
        record: Point,
        heads: Vec<(Id, Head)>,
        seal_to: Vec<(Id, Id)>,
    },
}

/// The gate's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "gate", rename_all = "snake_case")]
pub enum Gate {
    Readable,
    Sealed(KeyPlan),
    Blocked(Blocked),
}

/// What a device does with a sealed row before showing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Opening {
    Open,
    /// "Encrypted message". Tried again when lists or keys change.
    Waiting,
    /// "Update Semaphore Chat to read this".
    TooNew,
    /// "Can't open this message on this device".
    Damaged,
}

/// What the readers found for a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seals {
    /// The author's list and device are known.
    pub author_known: bool,
    /// There is a seal of the key for this device.
    pub sealed: bool,
    /// A reader said too new.
    pub too_new: bool,
    /// A reader of the header or message said damaged.
    pub damaged: bool,
}

impl State {
    fn restarts(&self, user: &str) -> u32 {
        self.people.get(user).map_or(0, |person| person.restarts)
    }

    fn members(&self, with: &str) -> [Id; 2] {
        let mut members = [self.own.user.clone(), with.to_owned()];
        members.sort();
        members
    }

    pub(super) fn write(&mut self, message: Id, chat: Id, with: Id) {
        let mode = self.chat_entry(&chat, &with).mode;
        let seen_restarts = self
            .members(&with)
            .into_iter()
            .map(|user| {
                let restarts = self.restarts(&user);
                (user, restarts)
            })
            .collect();
        self.outbox.entry(message).or_insert(Draft {
            chat,
            encrypted_when_written: mode != Mode::Readable,
            seen_restarts,
            rounds: 0,
        });
    }

    pub(super) fn tap_send(&mut self, message: &str) {
        let Some(draft) = self.outbox.get(message) else {
            return;
        };
        let seen = draft
            .seen_restarts
            .iter()
            .map(|(user, _)| (user.clone(), self.restarts(user)))
            .collect();
        if let Some(draft) = self.outbox.get_mut(message) {
            draft.seen_restarts = seen;
            draft.rounds = 0;
        }
    }

    pub(super) fn key_stale(&mut self, message: &str, out: &mut Vec<Action>) {
        let Some(draft) = self.outbox.get_mut(message) else {
            return;
        };
        draft.rounds = draft.rounds.saturating_add(1);
        let (chat, rounds) = (draft.chat.clone(), draft.rounds);
        if let Some(key) = self.keys.get_mut(&chat) {
            key.stale = true;
        }
        if rounds >= STALE_ROUNDS {
            out.push(Action::SayCouldNotSend {
                message: message.into(),
            });
            return;
        }
        if let Some(entry) = self.chats.get(&chat) {
            for user in self.members(&entry.with) {
                out.push(Action::FetchLists { user });
            }
        }
        out.push(Action::FetchRecords { chat });
    }

    /// The one gate. Asked at the moment of sending, every time: new messages, replies, edits,
    /// reactions, files, sharing, and every retry. A key it names is counted as used.
    pub fn outgoing(&mut self, message: &str, now: u64) -> Gate {
        let gate = self.gate(message, now);
        if let Gate::Sealed(KeyPlan::Use { .. }) = &gate
            && let Some(draft) = self.outbox.get(message)
            && let Some(key) = self.keys.get_mut(&draft.chat)
        {
            key.uses += 1;
        }
        gate
    }

    fn gate(&self, message: &str, now: u64) -> Gate {
        use Gate::Blocked as No;
        let Some(draft) = self.outbox.get(message) else {
            return No(Blocked::NoDraft);
        };
        let Some(chat) = self.chats.get(&draft.chat) else {
            return No(Blocked::NoDraft);
        };
        if chat.unchecked() {
            return No(Blocked::Unchecked);
        }
        if chat.mode == Mode::Readable && !draft.encrypted_when_written {
            return Gate::Readable;
        }
        if self.own.unreadable {
            return No(Blocked::NoKeys);
        }
        match self.own.status {
            Status::Listed => {}
            Status::Unstarted | Status::Waiting => return No(Blocked::Waiting),
            Status::Stopped => return No(Blocked::Stopped),
            Status::Removed => return No(Blocked::Removed),
        }
        let members = self.members(&chat.with);
        for user in &members {
            let seen = draft
                .seen_restarts
                .iter()
                .find(|(seen, _)| seen == user)
                .map_or(0, |(_, restarts)| *restarts);
            if self.restarts(user) > seen {
                return No(Blocked::StartedOver { user: user.clone() });
            }
        }
        for user in &members {
            if self
                .people
                .get(user)
                .is_some_and(|person| person.claimed.is_some())
            {
                return No(Blocked::Checking { user: user.clone() });
            }
        }
        let Some(newest) = chat.records.last() else {
            return No(Blocked::NoRecord);
        };
        let record = Point {
            number: newest.number,
            hash: newest.hash.clone(),
        };
        let mut heads = Vec::new();
        let mut seal_to = Vec::new();
        for user in &members {
            let Some(list) = self.people.get(user).and_then(|person| person.newest()) else {
                return No(Blocked::NoList { user: user.clone() });
            };
            heads.push((user.clone(), list.head()));
            seal_to.extend(
                list.active()
                    .into_iter()
                    .map(|entry| (user.clone(), entry.device.clone())),
            );
        }
        if let Some(key) = self.keys.get(&draft.chat)
            && !key.stale
            && key.record == record
            && key.heads == heads
            && key.uses < KEY_USES
            && now >= key.made_at
            && now - key.made_at < KEY_SECONDS
        {
            return Gate::Sealed(KeyPlan::Use {
                reference: key.key.clone(),
            });
        }
        Gate::Sealed(KeyPlan::Make {
            record,
            heads,
            seal_to,
        })
    }

    /// No device and no recovery key of this person is active: "Anna has no device that can read
    /// this right now."
    pub fn nobody_can_read(&self, user: &str) -> bool {
        self.people
            .get(user)
            .and_then(|person| person.newest())
            .is_none_or(|list| list.active().is_empty())
    }

    /// Whether this device may seal a key of its own person's to `target` by itself: the target
    /// was active at the own head the key's header names, and still is.
    pub fn may_repair(&self, own_head: &Head, target: &str) -> bool {
        let Some(person) = self.people.get(&self.own.user) else {
            return false;
        };
        self.may_hand_over(&[(self.own.user.clone(), own_head.clone())], target)
            && person.lists.iter().any(|list| {
                list.contains(own_head)
                    && list
                        .active_at(own_head.number)
                        .iter()
                        .any(|entry| entry.device == target)
            })
    }

    /// Whether an older key, with these heads in its header, may be sealed to `target` after the
    /// tap or the button: the target is an active entry of mine now, and the list that says so is
    /// at least as new as the head the header names for me. A head on a branch or generation this
    /// device left behind is older; one past the end of my list is not.
    pub fn may_hand_over(&self, heads: &[(Id, Head)], target: &str) -> bool {
        let Some(person) = self.people.get(&self.own.user) else {
            return false;
        };
        let Some(list) = person.newest() else {
            return false;
        };
        self.own.status == Status::Listed
            && !self.own.unreadable
            && list.find_active(target).is_some()
            && heads.iter().any(|(user, head)| {
                *user == self.own.user
                    && (!head.after(&list.head())
                        || person.lists.iter().any(|list| list.contains(head)))
            })
    }

    /// Whether this is an active app device of `user`, on the newest list accepted.
    pub fn is_app_device(&self, user: &str, device: &str) -> bool {
        self.people
            .get(user)
            .and_then(|person| person.newest())
            .and_then(|list| list.find_active(device))
            .is_some_and(|entry| entry.role == Role::App)
    }

    /// What to show for a sealed row with the key `key`.
    pub fn opening(&self, key: &str, found: Seals) -> Opening {
        if found.too_new {
            Opening::TooNew
        } else if self.own.bad_seals.get(key).copied().unwrap_or(0) > BAD_SEAL_TRIES {
            Opening::Damaged
        } else if self.own.unreadable
            || !matches!(self.own.status, Status::Listed | Status::Stopped)
            || !found.author_known
            || !found.sealed
        {
            Opening::Waiting
        } else if found.damaged {
            Opening::Damaged
        } else {
            Opening::Open
        }
    }
}
