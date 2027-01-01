//! This device: where its own list leaves it (2.4, "Stand" and "Stop"), its taps and leaving
//! (2.7), and the handover note (2.5).

use super::cap;
use super::off;
use super::{
    Action, Answer, BAD_SEAL_TRIES, ConsentFact, Id, List, MAX_BAD_KEYS, MAX_LISTS, MAX_REFUSED,
    MAX_REMOVING, Mark, Mode, Note, Removing, State, Status, Tell, bump,
};
use crate::{Kind, Role};
use std::cmp::Reverse;

const DAY: u64 = 24 * 60 * 60;

/// The generation of a new first entry. A server time more than a day ahead of the device's clock
/// is not believed. `None` if there is no next generation.
fn generation(highest: u64, now: u64, clock: u64) -> Option<u64> {
    let time = if now > clock.saturating_add(DAY) {
        clock
    } else {
        now
    };
    let highest = u32::try_from(highest).ok()?;
    let time = u32::try_from(time).unwrap_or(u32::MAX);
    crate::next_generation(highest, time).map(u64::from)
}

/// Whether an app may ask its person about a waiting device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    Ask,
    /// My own list is in doubt: new devices have to wait.
    Doubt,
    /// There is no room for another device.
    Full,
    No,
}

impl State {
    fn being_removed(&mut self, device: &str, list: &List) {
        if list.active().contains_key(device)
            && device != self.own.device
            && !self.removing_from(device, list.generation)
            && self.own.removing.len() < cap(MAX_REMOVING)
        {
            self.own.removing.push(Removing {
                device: device.to_owned(),
                generation: list.generation,
            });
        }
    }

    /// Whether this device is being removed from the list of that generation. A list started
    /// over has its own say, unless the switch says otherwise.
    fn removing_from(&self, device: &str, generation: u64) -> bool {
        self.own.removing.iter().any(|removing| {
            removing.device == device
                && (removing.generation == generation || off("removing_of_its_generation"))
        })
    }

    /// The same, for the list gone by.
    pub(super) fn is_removing(&self, device: &str) -> bool {
        self.mine()
            .is_some_and(|list| self.removing_from(device, list.generation))
    }

    /// The table "Stand". `before` is the list gone by before this event, `over` whether it was
    /// started over or forked, `none` whether the server has no list at all.
    pub(super) fn stand(
        &mut self,
        before: Option<List>,
        held: &[List],
        over: bool,
        none: bool,
        now: u64,
        clock: u64,
    ) {
        let list = self.mine().cloned();
        // What was being removed when this list came.
        let taken = self.own.removing.clone();
        if let Some(list) = &list {
            for entry in &list.entries {
                // New here: on no list that was accepted before this.
                let new = !held
                    .iter()
                    .any(|old| old.entries.iter().any(|o| o.hash == entry.hash));
                if entry.kind == Kind::Add
                    && new
                    && self.is_removing(&entry.by)
                    && !off("let_in_by_removed")
                {
                    self.being_removed(&entry.device, list);
                }
            }
            // A removal on another branch of the same list is not lost, if a device that could
            // sign it here made it. A device that is still to be let in leaves that to the others.
            let let_in = !matches!(self.own.status, Status::Unstarted | Status::Waiting)
                || off("waiting_takes_no_removal");
            let active = list.active();
            let gone: Vec<Id> = self
                .people
                .get(&self.own.user)
                .into_iter()
                .flat_map(|person| {
                    let older = person.lists.len().saturating_sub(1);
                    person.lists[..older].iter()
                })
                .filter(|other| other.generation == list.generation)
                // Judged once, when it is shown or given up for this one: not again later, by
                // what was shown before this device was let in.
                .filter(|other| {
                    off("removal_judged_once")
                        || before.as_ref() == Some(*other)
                        || !held.contains(other)
                })
                .flat_map(|other| &other.entries)
                .filter(|entry| entry.kind == Kind::Remove)
                .filter(|entry| {
                    off("fork_removal_signer")
                        || active.contains_key(entry.by.as_str()) && !self.is_removing(&entry.by)
                })
                .map(|entry| entry.device.clone())
                .collect();
            for device in gone
                .into_iter()
                .filter(|_| let_in && !off("removal_over_fork"))
            {
                self.being_removed(&device, list);
            }
            // Done only once a list of that generation shows the device removed.
            self.own.removing.retain(|removing| {
                if off("removal_kept_by_generation") {
                    return active.contains_key(removing.device.as_str());
                }
                removing.generation != list.generation
                    || !list.names(&removing.device)
                    || active.contains_key(removing.device.as_str())
            });
        }
        let me = self.own.device.clone();
        let entry = list
            .as_ref()
            .and_then(|list| list.active().get(me.as_str()).copied());
        let active = entry.is_some_and(|entry| entry.seal == self.own.seal);
        let removed = entry.is_none() && list.as_ref().is_some_and(|list| list.names(&me));
        match self.own.status {
            Status::Unstarted => {
                // Keys that are to be deleted are not listed again, whatever is shown next.
                let leaving = Action::NewKeys { keep_old: false };
                if self.todo.iter().any(|task| task.action == leaving)
                    && !off("removed_keys_stay_out")
                {
                    return;
                }
                if off("start_over_survives") {
                    self.own.starting = None;
                }
                if let Some(starting) = self.own.starting
                    && list
                        .as_ref()
                        .is_some_and(|list| list.generation >= starting)
                {
                    self.own.starting = None;
                    let started = list
                        .as_ref()
                        .and_then(|list| list.entries.first())
                        .is_some_and(|first| first.device == me);
                    if active && (started || off("starting_ends_on_own_list")) {
                        self.own.status = Status::Listed;
                    } else if !off("starting_ends_on_own_list") {
                        self.stop();
                    }
                }
                if self.own.status != Status::Unstarted || self.own.starting.is_some() {
                    return;
                }
                if removed {
                    self.task(Action::NewKeys { keep_old: false });
                } else if none && list.is_none() {
                    self.task(Action::Register { identity: None });
                    let starting = self
                        .todo
                        .iter()
                        .any(|t| matches!(t.action, Action::StartList { proof: false, .. }));
                    if let Some(generation) =
                        generation(0, now, clock).filter(|_| !starting || off("start_list_goes"))
                    {
                        self.task(Action::StartList {
                            generation,
                            proof: false,
                        });
                    }
                } else if active {
                    self.own.status = Status::Listed;
                } else if let Some(list) = &list {
                    self.own.status = Status::Waiting;
                    self.register(list);
                }
            }
            Status::Waiting => {
                if let Some(entry) = entry.filter(|_| active) {
                    self.own.status = Status::Listed;
                    let by_app = list
                        .as_ref()
                        .and_then(|list| list.entries.iter().find(|e| e.device == entry.by))
                        .is_none_or(|adder| adder.role == Role::App);
                    // A list this device started itself has no handover note.
                    if by_app && entry.by != me {
                        self.own.awaits_note = true;
                        self.task(Action::FetchNote);
                    } else if entry.by != me && !off("recovery_leaves_unknown") {
                        // Let in by the recovery key: no note comes, so chats may be unknown.
                        self.leave_unknown();
                    }
                    self.drop_tasks(|action| matches!(action, Action::Register { .. }));
                } else if removed {
                    if !off("waiting_is_remembered") {
                        self.leave_unknown();
                    }
                    self.own.status = Status::Unstarted;
                    self.task(Action::NewKeys { keep_old: false });
                } else if let Some(list) = &list
                    && !off("waiting_asks_again")
                {
                    // Again at every fetch: the server may have lost the request.
                    self.drop_tasks(|action| matches!(action, Action::Register { .. }));
                    self.register(list);
                }
            }
            Status::Listed => {
                let by_removing = removed
                    && list.as_ref().is_some_and(|list| {
                        list.entries
                            .iter()
                            .rev()
                            .find(|entry| entry.device == me)
                            .is_some_and(|entry| {
                                taken.iter().any(|r| {
                                    r.device == entry.by && r.generation == list.generation
                                })
                            })
                    });
                if over {
                    self.stop();
                } else if by_removing && !off("removed_by_removing_stops") {
                    // The keys stay: the device that says so is one this person is removing.
                    let user = self.own.user.clone();
                    let person = self.person_entry(&user);
                    person.restarts = bump(person.restarts);
                    person.claims_over |= !off("removed_by_removing_is_doubt");
                    self.stop();
                } else if removed {
                    self.leave(false);
                } else if let Some(list) = list {
                    self.still_listed(before, &list);
                }
            }
            Status::Stopped | Status::Removed => {}
        }
    }

    fn register(&mut self, list: &List) {
        self.task(Action::Register {
            identity: list.entries.first().map(|first| first.hash.clone()),
        });
    }

    /// The last row of "Stand": what the new entries of my list ask of a listed device.
    fn still_listed(&mut self, before: Option<List>, list: &List) {
        if self.own.awaits_note {
            self.task(Action::FetchNote);
        }
        let active = list.active();
        if let Some(before) = before.filter(|before| before.generation == list.generation) {
            for entry in list.entries.iter().skip(before.entries.len()) {
                let device = entry.device.clone();
                let here = active.contains_key(device.as_str());
                if entry.kind == Kind::Add && entry.by == self.own.device && here {
                    if entry.role == Role::App {
                        let history = self.own.adding.get(&device) == Some(&true);
                        // A device without its own note has none to hand on: `take_note`
                        // asks for this one.
                        if !self.own.awaits_note || off("note_waits_for_own") {
                            self.task(Action::WriteNote {
                                device: device.clone(),
                            });
                        }
                        if history {
                            self.task(Action::SealHistory { device });
                        }
                    } else {
                        self.task(Action::SealHistory { device });
                    }
                } else if entry.kind == Kind::Add && device != self.own.device && here {
                    self.tell(Tell::DeviceAdded {
                        device,
                        by: entry.by.clone(),
                    });
                }
            }
        }
        self.own.adding.retain(|device, _| !list.names(device));
        self.drop_tasks(|action| {
            matches!(
                action,
                Action::SealHistory { device } | Action::WriteNote { device }
                    if !active.contains_key(device.as_str())
            )
        });
    }

    /// "Stop": the list was started over elsewhere, or my devices don't agree about it.
    pub(super) fn stop(&mut self) {
        self.own.status = Status::Stopped;
        self.own.adding.clear();
        // New keys asked for before this was seen are no answer to it.
        self.drop_tasks(|action| {
            matches!(
                action,
                Action::SealHistory { .. } | Action::WriteNote { .. }
            ) || *action == Action::NewKeys { keep_old: true } && !off("stopped_stays_stopped")
        });
        self.drop_pending_off();
    }

    /// A pending turn-on stays: it holds what the person thinks is going to be encrypted.
    fn drop_pending_off(&mut self) {
        for chat in self.chats.values_mut() {
            if chat.turning.as_ref().is_some_and(|turning| !turning.on) {
                chat.turning = None;
            }
        }
    }

    pub(super) fn leave(&mut self, tell_server: bool) {
        self.own.status = Status::Removed;
        self.todo.clear();
        if tell_server {
            self.task(Action::RemoveSelf);
        }
        self.task(Action::DeleteKeys);
        self.task(Action::EndSession {
            device: self.own.device.clone(),
        });
        self.task(Action::DeleteState);
    }

    /// 2.7, `Keys`.
    pub(super) fn keys_made(&mut self, device: Id, seal: Mark) {
        self.own.device = device;
        self.own.seal = seal;
        // Keys that nothing asked for any more don't end a stop.
        let asked = self
            .todo
            .iter()
            .any(|task| matches!(task.action, Action::NewKeys { .. }));
        if self.own.status != Status::Stopped || asked || off("stopped_stays_stopped") {
            self.own.status = Status::Unstarted;
        }
        // What this device does not know stays unknown under new keys.
        if self.own.awaits_note && !off("keys_remember_awaited") {
            self.leave_unknown();
        }
        self.own.awaits_note = false;
        if off("keys_keep_left_out") {
            self.own.left_out = 0;
        }
        self.own.adding.clear();
        if !off("bad_seals_cleared") {
            self.own.bad_seals.clear();
        }
        self.keys.clear();
        self.drop_tasks(|action| {
            matches!(
                action,
                Action::NewKeys { .. }
                    | Action::Register { .. }
                    | Action::FetchNote
                    | Action::StartList { .. }
            )
        });
        self.task(Action::FetchLists {
            user: self.own.user.clone(),
        });
        self.drop_pending_off();
    }

    /// Whether the app may ask its person about a waiting device.
    pub fn ask_about(&self, device: &str, consent_for: &ConsentFact) -> Ask {
        if self.own.status == Status::Listed && self.claimed_me() {
            return Ask::Doubt;
        }
        let Some(list) = self.mine() else {
            return Ask::No;
        };
        let consent = &consent_for.0;
        let fits = consent.device == device
            && list
                .entries
                .first()
                .is_some_and(|first| first.hash == consent.identity);
        if !self.vouches() || list.names(device) || !fits {
            Ask::No
        } else if self.room(list).is_some() {
            Ask::Full
        } else {
            Ask::Ask
        }
    }

    /// 2.7, `TapYes`.
    pub(super) fn tap_yes(
        &mut self,
        device: Id,
        consent_for: &ConsentFact,
        history: bool,
    ) -> Answer {
        match self.ask_about(&device, consent_for) {
            Ask::Doubt => return Answer::Doubt,
            Ask::No => return Answer::None,
            Ask::Full if !self.own.adding.contains_key(&device) => {
                return self
                    .mine()
                    .and_then(|list| self.room(list))
                    .unwrap_or_default();
            }
            Ask::Full | Ask::Ask => {}
        }
        if !off("yes_ends_refusal") {
            self.own.refused.retain(|refused| *refused != device);
        }
        self.own.adding.insert(device, history);
        Answer::None
    }

    /// 2.7, `TapNo`: also takes back a yes given here, and is remembered.
    pub(super) fn tap_no(&mut self, device: Id) {
        if device == self.own.device && !off("no_never_for_itself") {
            return;
        }
        if !off("no_takes_back") {
            self.own.adding.remove(&device);
        }
        if !off("no_is_remembered") {
            self.own.refused.retain(|refused| *refused != device);
            self.own.refused.push(device.clone());
            let most = if off("refused_oldest_goes") {
                usize::MAX
            } else {
                cap(MAX_REFUSED)
            };
            let over = self.own.refused.len().saturating_sub(most);
            self.own.refused.drain(..over);
        }
        self.task(Action::EndSession { device });
    }

    /// The devices this person said no to, against my list: after every event.
    pub(super) fn refusals(&mut self) {
        let Some(list) = self.mine() else {
            return;
        };
        let active = list.active();
        let apps: Vec<Id> = self
            .own
            .refused
            .iter()
            .filter(|device| {
                active.get(device.as_str()).is_some_and(|entry| {
                    entry.role == Role::App || off("refusal_removes_apps_only")
                })
            })
            .cloned()
            .collect();
        // Off the list: there is nothing left to do.
        let done: Vec<Id> = self
            .own
            .refused
            .iter()
            .filter(|device| list.names(device) && !active.contains_key(device.as_str()))
            .cloned()
            .collect();
        if !off("removal_ends_refusal") {
            self.own.refused.retain(|device| !done.contains(device));
        }
        if !self.readable_keys() {
            if off("refused_kept_until_signed") {
                self.own.refused.retain(|device| !apps.contains(device));
            }
            return;
        }
        for device in apps {
            // Once: one that is being removed already changes nothing.
            if !off("refused_is_removed") {
                let _ = self.tap_remove(device);
            }
        }
    }

    /// 2.7, `TapRemove`: also while my own list is in doubt. A device that is not active yet is
    /// not let in; while this device can't remove, the session is ended at least.
    pub(super) fn tap_remove(&mut self, device: Id) -> Answer {
        if device == self.own.device {
            return Answer::None;
        }
        let active = self
            .mine()
            .is_some_and(|list| list.active().contains_key(device.as_str()));
        if !off("no_takes_back") {
            self.own.adding.remove(&device);
        }
        if !self.readable_keys() {
            self.task(Action::EndSession { device });
            return Answer::SessionOnly;
        }
        if active {
            if self.is_removing(&device) || self.own.removing.len() >= cap(MAX_REMOVING) {
                return Answer::None;
            }
            if !off("removal_remembered")
                && let Some(generation) = self.mine().map(|list| list.generation)
            {
                self.own.removing.push(Removing {
                    device: device.clone(),
                    generation,
                });
            }
        }
        self.task(Action::EndSession { device });
        Answer::None
    }

    pub(super) fn tap_send_history(&mut self, device: Id) {
        if self.vouches()
            && self
                .mine()
                .is_some_and(|list| list.active().contains_key(device.as_str()))
        {
            self.task(Action::SealHistory { device });
        }
    }

    /// 2.7, `TapSignOut`.
    pub(super) fn tap_sign_out(&mut self) -> Answer {
        let listed = self.own.status == Status::Listed;
        let last = self.mine().is_some_and(|list| {
            let apps: Vec<_> = list
                .active()
                .into_values()
                .filter(|entry| entry.role == Role::App)
                .collect();
            apps.len() == 1 && apps[0].device == self.own.device
        });
        if listed && last {
            return Answer::LastDevice;
        }
        self.leave(listed);
        Answer::None
    }

    /// 2.7, `TapStartOver`.
    pub(super) fn tap_start_over(
        &mut self,
        proven: bool,
        sealed: bool,
        now: u64,
        clock: u64,
    ) -> Answer {
        if !proven {
            return Answer::NeedsProof { warn: sealed };
        }
        // A second tap while the first list is on its way changes nothing.
        let making_keys = self
            .todo
            .iter()
            .any(|task| matches!(task.action, Action::NewKeys { .. }));
        if self.own.starting.is_some() && !making_keys && !off("start_over_once") {
            return Answer::None;
        }
        // A list made now could be older than the one everybody has.
        if now > clock.saturating_add(DAY) && !off("clock_wrong") {
            return Answer::ClockWrong;
        }
        let user = self.own.user.clone();
        // A generation more than a day ahead of the clock does not count.
        let highest = self
            .person_entry(&user)
            .lists
            .iter()
            .map(|list| list.generation)
            .filter(|generation| *generation <= clock.saturating_add(DAY))
            .max()
            .unwrap_or(0);
        let Some(next) = generation(highest, now, clock) else {
            return Answer::NoNextGeneration;
        };
        self.own.starting = Some(next);
        if self.own.status == Status::Waiting && !off("waiting_is_remembered") {
            self.leave_unknown();
        }
        self.own.status = Status::Unstarted;
        self.own.adding.clear();
        self.task(Action::NewKeys { keep_old: true });
        Answer::None
    }

    /// `CancelStartOver`: nothing unless a start is under way. New keys not made yet are not
    /// made while the ones here are on the list, which has to be fetched either way.
    pub(super) fn cancel_start_over(&mut self) {
        if self.own.starting.take().is_none() {
            return;
        }
        let listed = self.mine().is_some_and(|list| {
            list.active()
                .get(self.own.device.as_str())
                .is_some_and(|entry| entry.seal == self.own.seal)
        });
        if listed {
            self.drop_tasks(|action| *action == Action::NewKeys { keep_old: true });
        }
        self.task(Action::FetchLists {
            user: self.own.user.clone(),
        });
    }

    pub(super) fn tap_make_recovery(&mut self, device: Id, native: bool) -> Answer {
        if !native {
            return Answer::RecoveryNeedsApp;
        }
        match self.mine() {
            Some(list) if self.vouches() && !list.names(&device) => Answer::AddRecovery {
                old: list
                    .active()
                    .into_values()
                    .find(|entry| entry.role == Role::Recovery)
                    .map(|entry| entry.device.clone()),
                new: device,
            },
            _ => Answer::None,
        }
    }

    pub(super) fn recovery(&mut self, device: &str, consent_for: &ConsentFact) -> Answer {
        let usable = matches!(self.own.status, Status::Waiting | Status::Listed)
            && !self.own.unreadable
            && self.mine().is_some_and(|list| {
                list.active()
                    .get(device)
                    .is_some_and(|entry| entry.role == Role::Recovery)
                    && consent_for.0.device == device
                    && list
                        .entries
                        .first()
                        .is_some_and(|first| first.hash == consent_for.0.identity)
            });
        if usable {
            Answer::UseRecovery {
                add: self.own.status == Status::Waiting,
            }
        } else {
            Answer::RecoveryReplaced
        }
    }

    /// 2.7, `BadSeal`. Past the limit of counted keys, another one's seal is not deleted.
    pub(super) fn bad_seal(&mut self, key: Mark) {
        if !self.own.bad_seals.contains_key(&key) && self.own.bad_seals.len() >= cap(MAX_BAD_KEYS) {
            return;
        }
        let tries = self.own.bad_seals.entry(key.clone()).or_insert(0);
        *tries = bump(*tries);
        if *tries <= BAD_SEAL_TRIES {
            self.task(Action::DeleteOwnSeal { key });
        }
    }

    /// What is written into the handover note: chats and people in the order of contact, newest
    /// first, so that a note that is full leaves out the oldest.
    pub fn note(&self) -> Note {
        let met = |user: &str| match self.people.get(user) {
            Some(person) if !off("note_in_order_of_contact") => person.met,
            _ => 0,
        };
        let mut left_out = self.own.left_out;
        let mut chats: Vec<_> = self.chats.iter().collect();
        chats.sort_by_key(|(_, chat)| Reverse(met(&chat.with)));
        let chats = chats
            .into_iter()
            .filter_map(|(id, chat)| {
                let newest = chat.records.last().map(super::Record::point);
                let point = match (newest, &chat.named) {
                    (Some(a), Some(b)) if b.number > a.number => Some(b.clone()),
                    (a, b) => a.or_else(|| b.clone()),
                };
                // Encrypted, with no record to name it by: counted as left out.
                if point.is_none()
                    && self.mode_of(chat) != Mode::Readable
                    && !off("unnamed_chat_counted")
                {
                    left_out = bump(left_out);
                }
                Some((id.clone(), chat.with.clone(), point?))
            })
            .collect();
        let mut people: Vec<_> = self.people.iter().collect();
        people.sort_by_key(|(user, _)| Reverse(met(user)));
        let people = people
            .into_iter()
            .filter_map(|(user, person)| {
                let newest = person.newest()?.head();
                // The note has room for one head beyond the lists: the highest claimed.
                let claimed = person
                    .claims
                    .iter()
                    .map(|claim| &claim.head)
                    .max_by_key(|head| (head.generation, head.number));
                let others = if claimed.is_some() {
                    person.lists.len()
                } else {
                    person.lists.len() - 1
                };
                Some((
                    user.clone(),
                    claimed.cloned().unwrap_or(newest),
                    person.lists[..others].iter().map(List::head).collect(),
                ))
            })
            .collect();
        Note {
            chats,
            people,
            left_out,
        }
    }

    /// At least one chat is unknown to this device, until a note says otherwise.
    fn leave_unknown(&mut self) {
        self.own.left_out = self.own.left_out.max(1);
    }

    /// The app devices this one let in that are still on my list.
    fn let_in(&self) -> Vec<Id> {
        let me = &self.own.device;
        let active = self.mine().map(List::active).unwrap_or_default();
        active
            .into_values()
            .filter(|entry| entry.by == *me && entry.role == Role::App)
            .map(|entry| entry.device.clone())
            .collect()
    }

    /// Whether a device let in here waits for a note that this one can't write yet, for want
    /// of its own. Signing out would leave it waiting, so the keys stay.
    pub fn note_owed(&self) -> bool {
        self.own.status == Status::Listed
            && self.own.awaits_note
            && !off("note_owed_told")
            && !self.let_in().is_empty()
    }

    /// 2.5, `Note`: a doubt travels in it.
    pub(super) fn take_note(&mut self, note: Note) {
        if !self.own.awaits_note {
            return;
        }
        self.own.awaits_note = false;
        if !off("note_carries_left_out") {
            self.own.left_out = note.left_out;
        }
        self.drop_tasks(|action| *action == Action::FetchNote);
        // The notes that waited for this one.
        if self.own.status == Status::Listed && !off("waiting_notes_written") {
            for device in self.let_in() {
                self.task(Action::WriteNote { device });
            }
        }
        for (chat, with, record) in note.chats {
            if record.number != 0 {
                self.chat_entry(&chat, &with);
                self.named_record(&chat, &record);
            }
        }
        for (user, head, older) in note.people {
            if user == self.own.user {
                continue;
            }
            let person = self.person_entry(&user);
            person.wanted.extend(older);
            keep_newest(&mut person.wanted);
            // Compared with the list gone by, not with any accepted one.
            let newest = person.newest().cloned();
            if newest.as_ref().is_some_and(|list| list.contains(&head))
                || off("note_against_gone_by") && person.knows(&head)
            {
                continue;
            }
            let earlier = newest
                .as_ref()
                .is_some_and(|list| head.generation < list.generation);
            if newest.is_some_and(|list| !head.after(&list.head())) {
                person.wanted.push(head.clone());
                keep_newest(&mut person.wanted);
                if earlier {
                    self.older_named(&user);
                } else {
                    let me = self.own.user.clone();
                    self.contradiction(&user, &head, &me);
                }
            } else {
                let me = self.own.user.clone();
                self.claim(&user, &head, &me);
            }
            self.task(Action::FetchLists { user });
        }
    }
}

fn keep_newest<T>(all: &mut Vec<T>) {
    let over = all.len().saturating_sub(cap(MAX_LISTS));
    all.drain(..over);
}
