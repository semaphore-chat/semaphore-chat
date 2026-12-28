//! 2.8 and 3.3: the one gate every send goes through, the plan it gives, the keys it uses, who a
//! key may be sealed to, and what is shown for a sealed row.

use super::Person;
use super::off;
use super::{
    Action, Answer, BAD_SEAL_TRIES, Chat, Draft, Head, Id, KeyUse, MAX_BAD_KEYS, MAX_NUMBER, Mark,
    Mode, Point, Refusal, Rest, State, Status, Unsaved, bump,
};
use crate::Role;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The most messages, edits and reactions one key encrypts.
pub const KEY_USES: u64 = 5000;
/// How long a key is used: 30 days, in seconds.
pub const KEY_SECONDS: u64 = 30 * 24 * 60 * 60;
/// How often a refused send is tried before the person is told.
pub const STALE_ROUNDS: u64 = 3;

/// What a screen was drawn with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub encrypted: bool,
    /// Per member, how often they had started over.
    pub restarts: BTreeMap<Id, u64>,
}

/// Why nothing is sent now. The draft stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Blocked {
    NoDraft,
    /// "This device doesn't know yet whether this chat is encrypted. Finishing setup.", with
    /// "Try again" and "Write without encryption".
    FinishingSetup,
    /// "Waiting until encryption is on."
    TurningOn,
    /// The secret store can't be read.
    NoKeys,
    Waiting,
    Stopped,
    Removed,
    /// A device is still being removed.
    Removing,
    TooNew {
        user: Id,
    },
    /// "Not sent. Anna started over on new devices.", with "Send".
    StartedOver {
        user: Id,
    },
    /// A newer list was named and the server does not show it.
    Checking {
        user: Id,
    },
    /// The server's newest list is older than the one here.
    ServerLost {
        user: Id,
    },
    /// No record is here to name.
    NoRecord,
    NoList {
        user: Id,
    },
    CouldNotSend,
}

/// What a plan seals with.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Sealing {
    /// The key made before; `None` to make one.
    key: Option<Mark>,
    record: Point,
    heads: BTreeMap<Id, Head>,
    /// (user, device) for every seal of a new key.
    seal_to: Vec<(Id, Id)>,
}

/// What may be sent, as the gate said at one moment. Ask [`State::release`] just before posting.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    message: Id,
    draft: Draft,
    sealing: Option<Sealing>,
    now: u64,
}

impl Plan {
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Whether it goes sealed; else readable.
    pub fn sealed(&self) -> bool {
        self.sealing.is_some()
    }

    /// The key made before, to use again. `None` if a sealed plan needs a new one.
    pub fn key(&self) -> Option<&str> {
        self.sealing.as_ref()?.key.as_deref()
    }

    /// The record and heads a new key's header names.
    pub fn record(&self) -> Option<&Point> {
        self.sealing.as_ref().map(|sealing| &sealing.record)
    }

    pub fn heads(&self) -> Option<&BTreeMap<Id, Head>> {
        self.sealing.as_ref().map(|sealing| &sealing.heads)
    }

    /// (user, device) a new key is sealed to.
    pub fn seal_to(&self) -> &[(Id, Id)] {
        self.sealing.as_ref().map_or(&[], |s| &s.seal_to)
    }
}

/// The leave to post one message, made only from a plan the gate still agrees with.
#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    message: Id,
    key: Option<Mark>,
}

impl Release {
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The key to seal with; `None` for a readable message.
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }
}

/// The gate's answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Gate {
    Send(Plan),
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
    /// There is a seal of the key for this device, and it opens.
    pub sealed: bool,
    /// A reader said too new.
    pub too_new: bool,
    /// A reader of the header or message said damaged.
    pub damaged: bool,
}

impl State {
    fn restarts(&self, user: &str) -> u64 {
        self.people.get(user).map_or(0, |person| person.restarts)
    }

    fn members(&self, with: &str) -> [Id; 2] {
        let mut members = [self.own.user.clone(), with.to_owned()];
        members.sort();
        members
    }

    /// What the screen of a chat is drawn with: keep it with the screen and give it back with
    /// Send.
    pub fn seen(&self, chat: &str, with: &str) -> Seen {
        let turning_on = self.turning_on(chat);
        Seen {
            encrypted: self.mode(chat) != Mode::Readable || turning_on,
            restarts: self
                .members(with)
                .into_iter()
                .map(|user| {
                    let restarts = self.restarts(&user);
                    (user, restarts)
                })
                .collect(),
        }
    }

    /// A device that waits for a yes or for its note, that is starting a list, or that has
    /// chats it was never told of, knows nothing about a chat it has not seen on: it may not
    /// be readable. Records that never turned it on say nothing either.
    pub(super) fn finishing(&self, chat: &Chat) -> bool {
        let unsure = self.own.awaits_note
            || self.own.status == Status::Waiting && !off("finishing_while_waiting")
            || self.own.left_out > 0 && !off("cut_note_holds")
            // A person's very first device has no list to know of yet.
            || self.own.status == Status::Unstarted
                && self.mine().is_some()
                && !off("unstarted_with_list_holds");
        let records = !chat.records.is_empty() && off("off_record_keeps_hold");
        unsure && !chat.was_on && !chat.let_go && !records
    }

    fn turning_on(&self, chat: &str) -> bool {
        self.chats
            .get(chat)
            .and_then(|chat| chat.turning.as_ref())
            .is_some_and(|turning| turning.on)
    }

    /// 2.8, `Write`.
    pub(super) fn write(&mut self, message: Id, chat: Id, with: Id, seen: Seen) {
        if self.outbox.contains_key(&message) {
            return;
        }
        self.chat_entry(&chat, &with);
        self.meet(&with);
        let encrypted =
            seen.encrypted || self.mode(&chat) != Mode::Readable || self.turning_on(&chat);
        self.outbox.insert(
            message,
            Draft {
                chat,
                encrypted,
                seen: seen.restarts,
                rounds: 0,
            },
        );
    }

    /// 2.8, `TapRetry`.
    pub(super) fn retry(&mut self, message: &str) {
        let Some(draft) = self.outbox.get_mut(message) else {
            return;
        };
        draft.rounds = 0;
        let chat = draft.chat.clone();
        let mut users = vec![self.own.user.clone()];
        users.extend(self.chats.get(&chat).map(|entry| entry.with.clone()));
        for user in users {
            self.task(Action::FetchLists { user });
        }
        self.task(Action::FetchRecords { chat });
    }

    /// 2.8, `TapSend`: `seen` is what was on the screen.
    pub(super) fn tap_send(&mut self, message: &str, seen: Seen) {
        if let Some(draft) = self.outbox.get_mut(message) {
            draft.seen = seen.restarts;
            self.retry(message);
        }
        if off("send_carries_seen") {
            let now: BTreeMap<Id, u64> = self
                .outbox
                .get(message)
                .into_iter()
                .flat_map(|draft| draft.seen.keys())
                .map(|user| (user.clone(), self.restarts(user)))
                .collect();
            if let Some(draft) = self.outbox.get_mut(message) {
                draft.seen = now;
            }
        }
    }

    /// 2.8, `TapUseServerDevices`: only for what was on the screen. For my own devices it drops
    /// the claims, and on a stopped device goes on as "That was me" does; for a friend's it also
    /// takes an offered list, and writes the line.
    pub(super) fn tap_use_server_devices(
        &mut self,
        user: Id,
        head: Option<Head>,
        (claims, claims_over): (Vec<Head>, bool),
        offered: Option<Head>,
        message: Option<Id>,
    ) -> Answer {
        let mine = user == self.own.user;
        let person = self.person_entry(&user);
        let gone_by = person.newest().map(|list| list.head());
        let theirs = person.offered.as_ref().map(|list| list.head());
        let held = person.claims.iter().map(|claim| &claim.head);
        let usable = !claims.is_empty()
            || claims_over
            || !mine && offered.as_ref().is_some_and(|head| head.number > 0);
        let same = held.eq(&claims)
            && (person.claims_over == claims_over || off("button_carries_screen"))
            && theirs == offered
            && (gone_by == head || off("button_carries_screen"));
        if !same || !usable {
            return Answer::Stale;
        }
        person.claims.clear();
        person.claims_over = false;
        if mine {
            if self.own.status == Status::Stopped && !off("button_ends_stop") {
                self.task(Action::NewKeys { keep_old: true });
            }
        } else {
            match person.offered.take() {
                Some(list) if !list.entries.is_empty() => person.replace(list),
                _ => person.restarts = bump(person.restarts),
            }
            self.line(&user);
        }
        let restarts = self.restarts(&user);
        if let Some(draft) = message.and_then(|message| self.outbox.get_mut(&message)) {
            draft.seen.insert(user, restarts);
            draft.rounds = 0;
        }
        Answer::None
    }

    /// 2.8, `Refused`. A server that says "encrypted" has shown the chat to be.
    pub(super) fn refused(&mut self, message: &str, why: Refusal) {
        let Some(draft) = self.outbox.get(message) else {
            return;
        };
        let (rounds, chat) = (draft.rounds, draft.chat.clone());
        self.retry(message);
        if let Some(draft) = self.outbox.get_mut(message) {
            draft.rounds = bump(rounds);
        }
        if why == Refusal::Stale
            && let Some(key) = self.keys.get_mut(&chat)
        {
            key.stale = true;
        }
        if why == Refusal::Encrypted
            && !off("refused_encrypts")
            && let Some(entry) = self.chats.get_mut(&chat)
        {
            entry.encrypt();
        }
    }

    /// The table "The gate", first match.
    fn gate(&self, message: &str, now: u64) -> Result<(Draft, Option<Sealing>), Blocked> {
        let draft = self.outbox.get(message).ok_or(Blocked::NoDraft)?;
        let chat = self.chats.get(&draft.chat).ok_or(Blocked::NoDraft)?;
        let members = self.members(&chat.with);
        let tried = draft.rounds >= STALE_ROUNDS;
        if self.mode_of(chat) == Mode::Readable {
            if self.turning_on(&draft.chat) && !off("hold_while_turning_on") {
                return Err(Blocked::TurningOn);
            }
            if !draft.encrypted && self.finishing(chat) && !off("finishing_setup") {
                return Err(Blocked::FinishingSetup);
            }
            if !draft.encrypted || off("written_encrypted") {
                return if tried {
                    Err(Blocked::CouldNotSend)
                } else {
                    Ok((draft.clone(), None))
                };
            }
        }
        if self.own.unreadable {
            return Err(Blocked::NoKeys);
        }
        match self.own.status {
            Status::Listed => {}
            Status::Unstarted | Status::Waiting => return Err(Blocked::Waiting),
            Status::Stopped => return Err(Blocked::Stopped),
            Status::Removed => return Err(Blocked::Removed),
        }
        if self.removing_active().next().is_some() {
            return Err(Blocked::Removing);
        }
        let person = |user: &str| self.people.get(user);
        let first = |test: &dyn Fn(&str) -> bool| members.iter().find(|u| test(u)).cloned();
        if let Some(user) =
            first(&|u| person(u).is_some_and(|p| p.too_new) || chat.rest == Some(Rest::TooNew))
        {
            return Err(Blocked::TooNew { user });
        }
        if let Some(user) = first(&|u| self.restarts(u) != draft.seen.get(u).copied().unwrap_or(0))
            && !off("started_over_holds")
        {
            return Err(Blocked::StartedOver { user });
        }
        if let Some(user) = first(&|u| person(u).is_some_and(Person::claimed))
            && !off("claim_holds")
        {
            return Err(Blocked::Checking { user });
        }
        if let Some(user) = first(&|u| person(u).is_some_and(|p| p.offered.is_some()))
            && !off("offered_holds")
        {
            return Err(Blocked::ServerLost { user });
        }
        let record = chat.records.last().ok_or(Blocked::NoRecord)?.point();
        let mut heads = BTreeMap::new();
        let mut seal_to = Vec::new();
        for user in &members {
            let list = person(user)
                .and_then(|person| person.newest())
                .ok_or_else(|| Blocked::NoList { user: user.clone() })?;
            heads.insert(user.clone(), list.head());
            seal_to.extend(
                list.active()
                    .into_keys()
                    .map(|device| (user.clone(), device.to_owned())),
            );
        }
        if tried {
            return Err(Blocked::CouldNotSend);
        }
        let key = self
            .keys
            .get(&draft.chat)
            .filter(|key| {
                !key.stale
                    && key.record == record
                    && key.heads == heads
                    && (off("key_limits")
                        || key.uses < KEY_USES
                            && now >= key.made_at
                            && now - key.made_at < KEY_SECONDS)
            })
            .map(|key| key.key.clone());
        Ok((
            draft.clone(),
            Some(Sealing {
                key,
                record,
                heads,
                seal_to,
            }),
        ))
    }

    /// The one gate. Asked at the moment of sending, every time: new messages, replies, edits,
    /// reactions, files, sharing, and every retry. A key it names is counted as used.
    pub fn outgoing(mut self, message: &str, now: u64) -> Unsaved<Gate> {
        let gate = match self.gate(message, now) {
            Ok((draft, sealing)) => {
                if sealing.as_ref().is_some_and(|s| s.key.is_some())
                    && let Some(key) = self.keys.get_mut(&draft.chat)
                {
                    key.uses = bump(key.uses);
                }
                Gate::Send(Plan {
                    message: message.to_owned(),
                    draft,
                    sealing,
                    now,
                })
            }
            Err(blocked) => Gate::Blocked(blocked),
        };
        Unsaved::new(self, gate)
    }

    /// The new key of a plan was uploaded, or is about to be. The message it was made for is its
    /// first use.
    pub fn key_made(mut self, plan: &Plan, key: Mark) -> Unsaved<()> {
        if let Some(sealing) = &plan.sealing {
            self.keys.insert(
                plan.draft.chat.clone(),
                KeyUse {
                    key,
                    record: sealing.record.clone(),
                    heads: sealing.heads.clone(),
                    uses: 1,
                    made_at: plan.now.min(MAX_NUMBER),
                    stale: false,
                },
            );
        }
        Unsaved::new(self, ())
    }

    /// Whether the gate still says what the plan says: the same draft, readable or sealed, the
    /// record and the heads, and the key it uses again.
    pub fn still_good(&self, plan: &Plan, now: u64) -> bool {
        let Ok((draft, sealing)) = self.gate(&plan.message, now) else {
            return false;
        };
        if draft != plan.draft {
            return false;
        }
        match (&plan.sealing, sealing) {
            (None, None) => true,
            (Some(ours), Some(now)) => {
                let same_key = ours.key.as_ref().is_none_or(|ours| {
                    self.keys
                        .get(&draft.chat)
                        .is_some_and(|key| key.key == *ours && !key.stale)
                });
                ours.record == now.record && ours.heads == now.heads && same_key
            }
            _ => false,
        }
    }

    /// The last question before posting. The plan comes back if the answer is no.
    // What could not go through is handed back whole, to be tried again.
    #[allow(clippy::result_large_err)]
    pub fn release(&self, plan: Plan, now: u64) -> Result<Release, Plan> {
        if !self.still_good(&plan, now) {
            return Err(plan);
        }
        let key = match &plan.sealing {
            None => None,
            Some(sealing) => {
                let held = self.keys.get(&plan.draft.chat).filter(|key| {
                    !key.stale && key.record == sealing.record && key.heads == sealing.heads
                });
                match held {
                    Some(key) => Some(key.key.clone()),
                    None => return Err(plan),
                }
            }
        };
        Ok(Release {
            message: plan.message,
            key,
        })
    }

    /// No device and no recovery key of this person is active.
    pub fn nobody_can_read(&self, user: &str) -> bool {
        self.people
            .get(user)
            .and_then(|person| person.newest())
            .is_none_or(|list| list.active().is_empty())
    }

    /// Whether an older key, with `own_head` for me in its header, may be sealed to `target`
    /// after the tap or the button: this device vouches, the target is active on my newest list
    /// and not being removed, and that head is not after my newest or is known.
    pub fn may_hand_over(&self, own_head: &Head, target: &str) -> bool {
        let Some(person) = self.people.get(&self.own.user) else {
            return false;
        };
        let Some(list) = person.newest() else {
            return false;
        };
        self.vouches()
            && !self.is_removing(target)
            && list.active().contains_key(target)
            && (!own_head.after(&list.head()) || person.knows(own_head))
    }

    /// Whether this device may seal such a key to `target` by itself: as above, and the target
    /// was active at that head.
    pub fn may_repair(&self, own_head: &Head, target: &str) -> bool {
        self.may_hand_over(own_head, target)
            && self.people.get(&self.own.user).is_some_and(|person| {
                person.lists.iter().any(|list| {
                    list.contains(own_head) && list.active_at(own_head.number).contains_key(target)
                })
            })
    }

    /// Whether this is an active app device of `user`, on the newest list accepted.
    pub fn is_app_device(&self, user: &str, device: &str) -> bool {
        self.people
            .get(user)
            .and_then(|person| person.newest())
            .is_some_and(|list| list.app_active(device))
    }

    /// Whether it was an active app device at `head`, on an accepted list: for headers.
    pub fn is_app_device_at(&self, user: &str, head: &Head, device: &str) -> bool {
        self.people
            .get(user)
            .and_then(|person| person.lists.iter().find(|list| list.contains(head)))
            .is_some_and(|list| {
                list.active_at(head.number)
                    .get(device)
                    .is_some_and(|entry| entry.role == Role::App)
            })
    }

    /// What to show for a sealed row with the key `key`.
    pub fn opening(&self, key: &str, found: Seals) -> Opening {
        // A seal that opens wins over the count, and a key that is not counted has no tries used.
        let tries = self.own.bad_seals.get(key).copied();
        let out_of_tries = tries.is_some_and(|tries| tries > BAD_SEAL_TRIES)
            && (!found.sealed || off("opened_seal_wins"))
            || tries.is_none()
                && self.own.bad_seals.len() >= super::cap(MAX_BAD_KEYS)
                && off("uncounted_key_is_asked_for");
        if found.too_new {
            Opening::TooNew
        } else if out_of_tries {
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
