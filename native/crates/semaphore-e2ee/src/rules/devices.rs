//! Devices: what is done with a person's lists, and with this device's own entry, the tap, the
//! handover, leaving, starting over and the recovery key.

use super::{Action, BAD_SEAL_TRIES, ChatEvent, Event, Head, Id, ListFact, Mark, State};
use crate::{Kind, Role};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_APP_DEVICES: usize = 10;
const MAX_ENTRIES: usize = 1024;
const DAY: u64 = 24 * 60 * 60;
/// How long after this device learned of a removal a message may still name the list before it.
const REMOVAL_GRACE: u64 = 5 * 60;

/// What this device remembers of one person's lists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// Every list accepted, the newest last.
    #[serde(default)]
    pub lists: Vec<ListFact>,
    /// How often this person's list was started over, or forked, since first seen.
    #[serde(default)]
    pub restarts: u32,
    /// A head of this person's own that they, or the handover note, named and no list here
    /// reaches. Nothing is written to them meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed: Option<Head>,
    /// Claimed heads that turned out to be on another branch than the server shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<Head>,
    /// Heads of earlier generations from the handover note.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wanted: Vec<Head>,
}

/// How the server's newest list compares with ours.
enum Seen {
    Same,
    Longer,
    Shorter,
    Forked,
    Old,
}

fn compare(known: &ListFact, server: &ListFact) -> Seen {
    if server.generation > known.generation {
        Seen::Forked
    } else if server.generation < known.generation {
        Seen::Old
    } else if server.head() == known.head() {
        Seen::Same
    } else if server.contains(&known.head()) {
        Seen::Longer
    } else if known.contains(&server.head()) {
        Seen::Shorter
    } else {
        Seen::Forked
    }
}

impl Person {
    /// The list this device goes by.
    pub fn newest(&self) -> Option<&ListFact> {
        self.lists.last()
    }

    fn knows(&self, head: &Head) -> bool {
        self.lists.iter().any(|list| list.contains(head))
    }

    /// Take the server's lists. Returns whether the newest one was started over or forked, and
    /// how the server's newest compared.
    fn take(&mut self, mut server: Vec<ListFact>) -> (bool, Option<Seen>) {
        server.retain(|list| !list.entries.is_empty());
        server.sort_by_key(|list| list.generation);
        let Some(top) = server.pop() else {
            return (false, None);
        };
        let mut over = false;
        let seen = match self.lists.last() {
            None => {
                self.lists = server.clone();
                self.lists.push(top);
                None
            }
            Some(known) => {
                let seen = compare(known, &top);
                match seen {
                    Seen::Longer => {
                        self.lists.pop();
                        self.lists.push(top);
                    }
                    Seen::Forked => {
                        self.lists.retain(|list| !top.contains(&list.head()));
                        self.lists.push(top);
                        self.restarts += 1;
                        over = true;
                    }
                    Seen::Same | Seen::Shorter | Seen::Old => {}
                }
                Some(seen)
            }
        };
        // A list accepted earlier and left behind still grows: a record or header may be signed
        // by a device added to it since. An earlier generation not taken the first time comes in
        // only by the note.
        for list in server {
            let newest = self.lists.len().saturating_sub(1);
            if let Some(ours) = self.lists[..newest]
                .iter_mut()
                .find(|ours| list.number() > ours.number() && list.contains(&ours.head()))
            {
                *ours = list;
                continue;
            }
            if self.wanted.iter().any(|head| list.contains(head))
                && !self.knows(&list.head())
                && let Some(newest) = self.lists.len().checked_sub(1)
            {
                self.lists.insert(newest, list);
            }
        }
        (self.settle() && !over || over, seen)
    }

    /// Settle the claim against what is here now. A list that reaches the claimed place with
    /// something else there counts as a fork: true.
    fn settle(&mut self) -> bool {
        let Some(claim) = self.claimed.clone() else {
            return false;
        };
        if self.knows(&claim) {
            self.claimed = None;
            return false;
        }
        let reached = self.newest().is_some_and(|list| !claim.after(&list.head()));
        if reached {
            self.claimed = None;
            self.dropped.push(claim);
            self.restarts += 1;
        }
        reached
    }

    /// A head of their own that they named. True if it is newer than what is here.
    fn named(&mut self, head: Head) -> bool {
        if self.knows(&head)
            || self.dropped.contains(&head)
            || self.newest().is_some_and(|list| !head.after(&list.head()))
        {
            return false;
        }
        if self.claimed.as_ref().is_none_or(|claim| head.after(claim)) {
            self.claimed = Some(head);
        }
        true
    }
}

/// Where this device stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Has keys and has not seen its own list.
    #[default]
    Unstarted,
    Waiting,
    Listed,
    /// The list was started over elsewhere: no writing and no vouching.
    Stopped,
    /// Removed, or signed out.
    Removed,
}

/// A removal from my own list that this device saw happen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removal {
    pub generation: u32,
    pub number: u32,
    pub at: u64,
    /// The chats in which the hint was given.
    #[serde(default)]
    pub hinted: Vec<Id>,
}

/// What this device remembers of itself. Its lists are in the person of its user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    pub user: Id,
    pub device: Id,
    pub seal: Mark,
    #[serde(default)]
    pub status: Status,
    /// The secret store can't be read.
    #[serde(default)]
    pub unreadable: bool,
    /// The first entry of the list this device consented to join.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consented: Option<Mark>,
    /// The note is wanted: set when another device added this one, until one is taken.
    #[serde(default)]
    pub awaits_note: bool,
    /// Per device, how many keys of the history have reached the server.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub history: BTreeMap<Id, u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<Removal>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bad_seals: BTreeMap<Mark, u8>,
}

impl Own {
    pub(super) fn new(user: Id, device: Id, seal: Mark) -> Self {
        Self {
            user,
            device,
            seal,
            status: Status::Unstarted,
            unreadable: false,
            consented: None,
            awaits_note: false,
            history: BTreeMap::new(),
            removals: Vec::new(),
            bad_seals: BTreeMap::new(),
        }
    }
}

/// The generation of a new first entry. A server time more than a day ahead of the device's
/// clock is not believed.
fn generation(highest: u32, now: u64, clock: u64) -> Option<u32> {
    let time = if now > clock.saturating_add(DAY) {
        clock
    } else {
        now
    };
    crate::next_generation(highest, u32::try_from(time).unwrap_or(u32::MAX))
}

impl State {
    fn my_list(&self) -> Option<&ListFact> {
        self.people
            .get(&self.own.user)
            .and_then(|person| person.newest())
    }

    fn lists(
        &mut self,
        user: Id,
        lists: Vec<ListFact>,
        now: u64,
        clock: u64,
        out: &mut Vec<Action>,
    ) {
        let mine = user == self.own.user;
        let person = self.people.entry(user.clone()).or_default();
        let before = person.newest().cloned();
        let (over, seen) = person.take(lists.clone());
        let after = person.newest().cloned();
        if lists.iter().all(|list| list.entries.is_empty()) {
            if mine && after.is_some() {
                out.push(Action::HandBackList { proof: false });
            }
        } else if let Some(list) = &after {
            match seen {
                Some(Seen::Shorter) => {
                    let from = lists
                        .iter()
                        .find(|server| server.generation == list.generation)
                        .map_or(0, ListFact::number);
                    out.push(Action::HandBackEntries {
                        user: user.clone(),
                        generation: list.generation,
                        from,
                    });
                }
                // The server has only an older list: only its owner can give it the newer one.
                Some(Seen::Old) if mine => out.push(Action::HandBackList { proof: true }),
                _ => {}
            }
        }
        if !mine {
            if over {
                out.push(Action::StartedOver { user });
            }
            return;
        }

        if self.own.status == Status::Listed
            && !over
            && let Some((old, new)) = before.as_ref().zip(after.as_ref())
            && old.generation == new.generation
        {
            let fresh = new.entries.iter().zip(1u32..).skip(old.entries.len());
            for (entry, number) in fresh {
                if entry.kind == Kind::Remove && entry.device != self.own.device {
                    self.own.removals.push(super::devices::Removal {
                        generation: new.generation,
                        number,
                        at: clock,
                        hinted: Vec::new(),
                    });
                }
            }
        }
        self.stand(over, lists.is_empty(), now, clock, out);
    }

    /// Where my own list leaves this device.
    fn stand(&mut self, over: bool, none: bool, now: u64, clock: u64, out: &mut Vec<Action>) {
        let list = self.my_list().cloned();
        let device = self.own.device.clone();
        let entry = list.as_ref().and_then(|list| list.find_active(&device));
        let active = entry.is_some_and(|entry| entry.seal == self.own.seal);
        if entry.is_some() && !active {
            out.push(Action::Log {
                reason: "my entry holds another seal key".into(),
            });
        }
        let removed = entry.is_none() && list.as_ref().is_some_and(|list| list.names(&device));
        let identity = list
            .as_ref()
            .and_then(|list| list.entries.first())
            .map(|first| first.hash.clone());
        match self.own.status {
            Status::Unstarted => {
                if removed {
                    out.push(Action::NewKeys { keep_old: false });
                    return;
                }
                out.push(Action::Register);
                match identity {
                    None if none => {
                        if let Some(generation) = generation(0, now, clock) {
                            out.push(Action::StartList { generation });
                        }
                    }
                    Some(_) if active => self.own.status = Status::Listed,
                    Some(identity) => {
                        self.own.status = Status::Waiting;
                        self.own.consented = Some(identity.clone());
                        out.push(Action::Consent { identity });
                    }
                    None => {}
                }
            }
            Status::Waiting => {
                if active {
                    self.own.status = Status::Listed;
                    self.own.awaits_note = true;
                    out.push(Action::FetchNote);
                } else if removed {
                    out.push(Action::NewKeys { keep_old: false });
                    self.own.status = Status::Unstarted;
                } else if let Some(identity) = identity
                    && self.own.consented.as_ref() != Some(&identity)
                {
                    self.own.consented = Some(identity.clone());
                    out.push(Action::Consent { identity });
                }
            }
            Status::Listed => {
                if over {
                    self.own.status = Status::Stopped;
                    out.push(Action::SayStartedElsewhere);
                } else if removed {
                    self.own.status = Status::Removed;
                    out.push(Action::DeleteKeys);
                    out.push(Action::SignOut);
                }
            }
            Status::Stopped | Status::Removed => {}
        }
    }

    fn leave(&mut self, out: &mut Vec<Action>) {
        if self.own.status == Status::Listed {
            out.push(Action::RemoveEntry {
                device: self.own.device.clone(),
            });
        }
        out.push(Action::DeleteKeys);
        out.push(Action::EndSession {
            device: self.own.device.clone(),
        });
        self.own.status = Status::Removed;
    }

    /// Whether this device may speak for the list: listed, and able to read its keys.
    fn vouches(&self) -> bool {
        self.own.status == Status::Listed && !self.own.unreadable
    }

    fn tap_yes(&mut self, device: Id, consent_ok: bool, history: bool, out: &mut Vec<Action>) {
        let Some(list) = self.my_list() else { return };
        if !self.vouches() || list.names(&device) {
            return;
        }
        if !consent_ok {
            out.push(Action::Log {
                reason: "consent does not fit my list".into(),
            });
            return;
        }
        let active = list.active();
        let apps = active.iter().filter(|e| e.role == Role::App).count();
        // An add is only taken while there is room left to remove every active device.
        if MAX_ENTRIES.saturating_sub(list.entries.len() + 1) < active.len() + 1 {
            out.push(Action::SayListFull);
        } else if apps >= MAX_APP_DEVICES {
            out.push(Action::SayPickDeviceToRemove);
        } else {
            out.push(Action::AddEntry {
                device: device.clone(),
            });
            out.push(Action::WriteNote {
                device: device.clone(),
            });
            if history {
                self.own.history.insert(device.clone(), 0);
                out.push(Action::SealHistory { device, from: 0 });
            }
        }
    }

    pub(super) fn apply_devices(&mut self, event: Event, out: &mut Vec<Action>) {
        match event {
            Event::Lists {
                user,
                lists,
                now,
                clock,
            } => self.lists(user, lists, now, clock, out),
            Event::BadList { user, too_new } => out.push(Action::Log {
                reason: format!(
                    "a list of {user} is {}",
                    if too_new { "too new" } else { "damaged" }
                ),
            }),
            Event::NamedHead { user, head } => {
                if user != self.own.user && self.people.entry(user.clone()).or_default().named(head)
                {
                    out.push(Action::FetchLists { user });
                }
            }
            Event::NamedMyHead {
                chat,
                head,
                newest,
                at,
            } => {
                for removal in &mut self.own.removals {
                    if newest
                        && head.generation == removal.generation
                        && head.number < removal.number
                        && at > removal.at.saturating_add(REMOVAL_GRACE)
                        && !removal.hinted.contains(&chat)
                    {
                        removal.hinted.push(chat.clone());
                        out.push(Action::HintRemovedDevice { chat: chat.clone() });
                    }
                }
            }
            Event::Keys { device, seal } => {
                self.own.device = device;
                self.own.seal = seal;
                self.own.status = Status::Unstarted;
                self.own.consented = None;
                self.own.awaits_note = false;
            }
            Event::KeysReadable { readable } => {
                self.own.unreadable = !readable;
                if !readable {
                    out.push(Action::SayCantReadKeys);
                }
            }
            Event::Note { chats, people } => {
                if !self.own.awaits_note {
                    return;
                }
                self.own.awaits_note = false;
                for (chat, with, record) in chats {
                    self.chat_entry(&chat, &with)
                        .apply(&chat, ChatEvent::Floor { record }, out);
                }
                for (user, head) in people {
                    if user == self.own.user {
                        continue;
                    }
                    let person = self.people.entry(user.clone()).or_default();
                    person.wanted.push(head.clone());
                    if person.named(head) {
                        out.push(Action::FetchLists { user });
                    }
                }
            }
            Event::DeviceWaiting { device, consent_ok } => {
                if self.vouches()
                    && consent_ok
                    && self.my_list().is_some_and(|list| !list.names(&device))
                {
                    out.push(Action::AskNewDevice { device });
                }
            }
            Event::TapYes {
                device,
                consent_ok,
                history,
            } => self.tap_yes(device, consent_ok, history, out),
            Event::TapNo { device } => out.push(Action::EndSession { device }),
            Event::TapSendHistory { device } => {
                if self.vouches()
                    && self
                        .my_list()
                        .is_some_and(|list| list.find_active(&device).is_some())
                {
                    let from = self.own.history.get(&device).copied().unwrap_or(0);
                    self.own.history.insert(device.clone(), from);
                    out.push(Action::SealHistory { device, from });
                }
            }
            Event::HistorySent { device, done, rest } => {
                if !rest {
                    self.own.history.remove(&device);
                } else if self.vouches()
                    && self
                        .my_list()
                        .is_some_and(|list| list.find_active(&device).is_some())
                {
                    self.own.history.insert(device.clone(), done);
                    out.push(Action::SealHistory { device, from: done });
                }
            }
            Event::TapRemove { device } => {
                if self.vouches()
                    && self
                        .my_list()
                        .is_some_and(|list| list.find_active(&device).is_some())
                {
                    self.own.history.remove(&device);
                    out.push(Action::RemoveEntry {
                        device: device.clone(),
                    });
                    out.push(Action::EndSession { device });
                }
            }
            Event::TapSignOut => {
                let last = self.own.status == Status::Listed
                    && self.my_list().is_some_and(|list| {
                        list.active()
                            .iter()
                            .filter(|entry| entry.role == Role::App)
                            .all(|entry| entry.device == self.own.device)
                    });
                if last {
                    out.push(Action::WarnLastDevice);
                } else {
                    self.leave(out);
                }
            }
            Event::TapSignOutKeep => out.push(Action::EndSession {
                device: self.own.device.clone(),
            }),
            Event::TapSignOutDelete => self.leave(out),
            Event::SessionEnded => {}
            Event::TapThatWasMe => {
                if self.own.status == Status::Stopped {
                    out.push(Action::NewKeys { keep_old: true });
                }
            }
            Event::TapStartOver {
                proven,
                anything_sealed,
                now,
                clock,
            } => {
                if !proven {
                    out.push(Action::AskProof {
                        warn: anything_sealed,
                    });
                    return;
                }
                let highest = self
                    .people
                    .get(&self.own.user)
                    .and_then(|person| person.lists.iter().map(|list| list.generation).max())
                    .unwrap_or(0);
                match generation(highest, now, clock) {
                    Some(generation) => {
                        out.push(Action::NewKeys { keep_old: true });
                        out.push(Action::StartList { generation });
                    }
                    None => out.push(Action::SayNoNextGeneration),
                }
            }
            Event::TapMakeRecovery { device, native } => {
                if !native {
                    out.push(Action::SayRecoveryNeedsApp);
                } else if self.vouches()
                    && let Some(list) = self.my_list()
                    && !list.names(&device)
                {
                    if let Some(old) = list.active().iter().find(|e| e.role == Role::Recovery) {
                        out.push(Action::RemoveEntry {
                            device: old.device.clone(),
                        });
                    }
                    out.push(Action::AddRecovery {
                        device: device.clone(),
                    });
                    self.own.history.insert(device.clone(), 0);
                    out.push(Action::SealHistory { device, from: 0 });
                }
            }
            Event::Recovery { device, consent_ok } => {
                if self.own.status != Status::Waiting || self.own.unreadable {
                    return;
                }
                let fits = consent_ok
                    && self.my_list().is_some_and(|list| {
                        list.find_active(&device)
                            .is_some_and(|entry| entry.role == Role::Recovery)
                    });
                if fits {
                    out.push(Action::AddSelfByRecovery);
                    out.push(Action::SealFromRecovery);
                } else {
                    out.push(Action::SayRecoveryReplaced);
                }
                out.push(Action::ForgetRecovery);
            }
            Event::BadSeal { key } => {
                let tries = self.own.bad_seals.entry(key.clone()).or_insert(0);
                *tries = tries.saturating_add(1);
                if *tries <= BAD_SEAL_TRIES {
                    out.push(Action::DeleteOwnSeal { key });
                } else {
                    out.push(Action::MarkDamaged { key });
                }
            }
            Event::Chat { .. }
            | Event::Write { .. }
            | Event::TapSend { .. }
            | Event::KeyMade { .. }
            | Event::KeyStale { .. }
            | Event::Done { .. } => unreachable!("handled by apply"),
        }
    }
}
