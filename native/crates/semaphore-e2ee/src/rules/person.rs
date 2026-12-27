//! 2.4: a person's lists.

use super::cap;
use super::off;
use super::{
    Action, Claim, Entry, Head, List, ListFact, MAX_CLAIMS, MAX_LISTS, MAX_OLDER_ENTRIES, Person,
    State, Status, Tell, bump,
};
use crate::{Kind, Role};
use std::collections::BTreeMap;

impl List {
    pub(super) fn head(&self) -> Head {
        Head {
            generation: self.generation,
            number: self.entries.len() as u64,
            hash: self
                .entries
                .last()
                .map(|entry| entry.hash.clone())
                .unwrap_or_default(),
        }
    }

    /// Whether this list has that entry at that place.
    pub(super) fn contains(&self, head: &Head) -> bool {
        self.generation == head.generation
            && usize::try_from(head.number)
                .ok()
                .and_then(|number| number.checked_sub(1))
                .and_then(|at| self.entries.get(at))
                .is_some_and(|entry| entry.hash == head.hash)
    }

    /// The devices active once entry `number` had been added, each with the entry that says how.
    pub(super) fn active_at(&self, number: u64) -> BTreeMap<&str, &Entry> {
        let mut active = BTreeMap::new();
        let number = usize::try_from(number).unwrap_or(usize::MAX);
        for entry in self.entries.iter().take(number) {
            if entry.kind == Kind::Remove {
                active.remove(entry.device.as_str());
            } else {
                active.insert(entry.device.as_str(), entry);
            }
        }
        active
    }

    pub(super) fn active(&self) -> BTreeMap<&str, &Entry> {
        self.active_at(u64::MAX)
    }

    /// Whether any entry ever named this device.
    pub(super) fn names(&self, device: &str) -> bool {
        self.entries.iter().any(|entry| entry.device == device)
    }

    pub(super) fn app_active(&self, device: &str) -> bool {
        self.active()
            .get(device)
            .is_some_and(|entry| entry.role == Role::App)
    }
}

impl Person {
    /// Whether something is claimed.
    pub(super) fn claimed(&self) -> bool {
        !self.claims.is_empty() || self.claims_over
    }

    /// The list this device goes by.
    pub fn newest(&self) -> Option<&List> {
        self.lists.last()
    }

    pub(super) fn knows(&self, head: &Head) -> bool {
        self.lists.iter().any(|list| list.contains(head))
    }

    fn keep(&mut self) {
        let over = self.lists.len().saturating_sub(cap(MAX_LISTS));
        self.lists.drain(..over);
        // The entries of the lists not gone by have a limit of their own.
        let older = self.lists.len().saturating_sub(1);
        let mut entries: usize = self.lists[..older].iter().map(|l| l.entries.len()).sum();
        while entries > cap(MAX_OLDER_ENTRIES) {
            entries -= self.lists.remove(0).entries.len();
        }
    }

    /// "Take as the newest": the longer list of it that is accepted already stands for it.
    pub(super) fn replace(&mut self, list: List) {
        let list = self
            .lists
            .iter()
            .find(|ours| ours.contains(&list.head()))
            .cloned()
            .unwrap_or(list);
        self.lists.retain(|ours| !list.contains(&ours.head()));
        self.lists.push(list);
        self.restarts = bump(self.restarts);
        self.keep();
    }

    /// Step 4: settle the claims. One on the list gone by is done. One that a list here has
    /// elsewhere, or that the list gone by has reached or passed, is contradicted and given
    /// back. A head of a later generation than the list gone by stays until that list has it.
    /// One of an earlier generation is no doubt about a friend who started over since: it is
    /// dropped, and `true` says that one was.
    fn settle(&mut self, mine: bool) -> (Vec<Claim>, bool) {
        let mut older = false;
        let mut contradicted = Vec::new();
        for claim in std::mem::take(&mut self.claims) {
            let head = &claim.head;
            let newest = self.newest();
            if newest.is_some_and(|list| list.contains(head))
                || off("claim_on_newest") && self.knows(head)
            {
                continue;
            }
            let earlier = newest.is_some_and(|list| head.generation < list.generation);
            if earlier && !mine {
                older = true;
                continue;
            }
            let later = newest.is_some_and(|list| head.generation > list.generation)
                && !off("later_generation_stays_claimed");
            let reached = newest.is_some_and(|list| !head.after(&list.head()));
            if !later && (self.knows(head) || reached) {
                contradicted.push(claim);
            } else {
                self.claims.push(claim);
            }
        }
        (contradicted, older)
    }
}

impl State {
    /// There is contact with `user` now: they come first in the order of contact.
    pub(super) fn meet(&mut self, user: &str) {
        let contacts = self.contacts;
        let met = self.person_entry(user).met;
        if met != 0 && met == contacts || off("contact_is_kept") {
            return;
        }
        self.contacts = bump(contacts);
        let now = self.contacts;
        self.person_entry(user).met = now;
    }

    pub(super) fn person_entry(&mut self, user: &str) -> &mut Person {
        self.people.entry(user.to_owned()).or_default()
    }

    /// Somebody trusted named this head of `user`; `by` is who. A head the list gone by has, or
    /// one of an earlier generation, says nothing. A later one is claimed, any other one
    /// contradicts that list.
    pub(super) fn heard(&mut self, user: &str, head: &Head, by: &str) {
        let person = self.person_entry(user);
        if off("known_head_claimed") && person.knows(head) {
            return;
        }
        let newest = person.newest();
        if newest.is_some_and(|list| list.contains(head) || list.generation > head.generation) {
            return;
        }
        if newest.is_none_or(|list| head.after(&list.head())) {
            self.claim(user, head, by);
        } else if !self.contradiction(user, head, by) {
            return;
        }
        self.task(Action::FetchLists {
            user: user.to_owned(),
        });
    }

    /// Keep the claim. One more than there is room for is not kept, and holds on its own.
    pub(super) fn claim(&mut self, user: &str, head: &Head, by: &str) {
        let me = self.own.user.clone();
        let person = self.person_entry(user);
        if let Some(claim) = person.claims.iter_mut().find(|c| c.head == *head) {
            if by == me {
                claim.by = me;
            }
            return;
        }
        if off("all_claims_kept") {
            if person.claims.iter().any(|c| c.head.after(head)) {
                return;
            }
            person.claims.clear();
        }
        if person.claims.len() >= cap(MAX_CLAIMS) {
            person.claims_over |= !off("claims_over_holds");
            return;
        }
        person.claims.push(Claim {
            head: head.clone(),
            by: by.to_owned(),
        });
    }

    /// A named head that the list here contradicts: another branch, which is doubt that only
    /// the button ends. Each counts once, and holds what waits. My own list stops this device
    /// only on my own word. Whether it was counted.
    pub(super) fn contradiction(&mut self, user: &str, head: &Head, by: &str) -> bool {
        let me = self.own.user.clone();
        let (mine, by_me) = (user == me, by == me);
        let person = self.person_entry(user);
        let known = person
            .contradicted
            .iter()
            .any(|c| c.head == *head && (!mine || c.by == me || !by_me));
        if known && !off("contradiction_once") {
            return false;
        }
        person.contradicted.push(Claim {
            head: head.clone(),
            by: by.to_owned(),
        });
        let over = person.contradicted.len().saturating_sub(cap(MAX_CLAIMS));
        person.contradicted.drain(..over);
        person.restarts = bump(person.restarts);
        if !mine {
            person.claims_over |= !off("contradiction_is_doubt");
        } else if by_me || off("friends_word_does_not_stop") {
            person.claims_over |= !off("own_contradiction_is_doubt");
            if self.own.status == Status::Listed {
                self.stop();
            }
        } else {
            person.claims_over |= !off("friends_word_is_doubt");
            self.tell(Tell::OwnDevicesQuestioned { by: by.to_owned() });
        }
        true
    }

    /// A friend's list was named that is of an earlier generation than the one gone by: they
    /// started over since. No doubt, and a line.
    pub(super) fn older_named(&mut self, user: &str) {
        if off("older_named_has_line") {
            return;
        }
        let person = self.person_entry(user);
        person.restarts = bump(person.restarts);
        self.line(user);
    }

    /// The line "started over".
    pub(super) fn line(&mut self, user: &str) {
        let count = self.person_entry(user).restarts;
        self.tell(Tell::StartedOver {
            user: user.to_owned(),
            count,
        });
    }

    /// 2.4, `Lists`, steps 1 to 8.
    pub(super) fn lists(&mut self, user: String, lists: Vec<ListFact>, now: u64, clock: u64) {
        let mine = user == self.own.user;
        let (status, starting, device) =
            (self.own.status, self.own.starting, self.own.device.clone());
        self.drop_tasks(|action| matches!(action, Action::FetchLists { user: of } if *of == user));
        let mut server: Vec<List> = lists
            .into_iter()
            .map(|fact| fact.0)
            .filter(|list| !list.entries.is_empty())
            .collect();
        server.sort_by_key(|list| list.generation);
        let person = self.person_entry(&user);
        let before = person.newest().cloned();
        let accepted = person.lists.len();
        let held: Vec<List> = person.lists.clone();
        let mut own_start = false;
        let mut over = false;
        if !server.is_empty() {
            person.too_new = false;
        }
        if server.is_empty() {
            if !person.lists.is_empty() {
                person.offered = Some(List {
                    generation: 0,
                    entries: Vec::new(),
                });
            }
        } else if person.lists.is_empty() {
            person.lists = server.clone();
            person.keep();
        } else {
            let top = server[server.len() - 1].clone();
            let known = person.lists[person.lists.len() - 1].clone();
            person.offered = None;
            let started = server
                .iter()
                .find(|list| {
                    mine && Some(list.generation) == starting
                        && list.entries[0].device == device
                        && !off("starting_list_wins")
                })
                .cloned();
            if let Some(started) = started {
                person.replace(started.clone());
                over = true;
                own_start = true;
                server.retain(|list| *list != started);
                server.push(started);
            } else if top.generation < known.generation {
                let on_no_list = matches!(status, Status::Unstarted | Status::Waiting);
                if mine && on_no_list && starting.is_none() && !off("waiting_follows_server") {
                    person.replace(top);
                    over = true;
                } else {
                    person.offered = Some(top);
                }
            } else if top.generation == known.generation && top.contains(&known.head()) {
                let at = person.lists.len() - 1;
                person.lists[at] = top;
            } else if !known.contains(&top.head()) {
                person.replace(top);
                over = true;
            }
            // Step 3: the server's other lists.
            let newest = person.newest().cloned();
            let offered = person.offered.is_some();
            for list in server
                .iter()
                .filter(|list| offered || Some(*list) != newest.as_ref())
            {
                let older = person.lists.len().saturating_sub(1);
                let hit = person.lists[..older]
                    .iter()
                    .position(|ours| list.contains(&ours.head()));
                if let Some(hit) = hit {
                    person.lists[hit] = list.clone();
                } else if person.wanted.iter().any(|head| list.contains(head))
                    && !person.knows(&list.head())
                {
                    person.lists.insert(older, list.clone());
                }
            }
            person.keep();
        }
        // A start-over of this device that the server shows: what was in doubt about the lists
        // before it, and what was being removed from them, ends here and not at the tap. After
        // a cancel it doesn't end: a list that begins with this device can be an old one then,
        // which the server left for another list and shows again.
        let started_anew = person
            .newest()
            .filter(|new| {
                mine && new.entries[0].device == device
                    && (starting == Some(new.generation)
                        || off("canceled_start_keeps_doubt")
                            && before
                                .as_ref()
                                .is_some_and(|old| new.generation > old.generation))
            })
            .map(|new| new.generation);
        if let Some(generation) = started_anew {
            person
                .claims
                .retain(|claim| claim.head.generation > generation);
            person.claims_over = false;
        }
        // Another branch of a generation that was here already is doubt, whoever's list it is.
        let branched = over
            && !own_start
            && person.newest().is_some_and(|new| {
                held.iter().any(|old| {
                    old.generation == new.generation
                        && !new.contains(&old.head())
                        && !old.contains(&new.head())
                })
            });
        let switch = if mine {
            "own_branch_is_doubt"
        } else {
            "branch_is_doubt"
        };
        person.claims_over |= branched && !off(switch);
        let started_over = !mine
            && over
            && person.newest().map(|l| l.generation) != before.as_ref().map(|l| l.generation);
        let (contradicted, older) = person.settle(mine);
        let changed = before != person.newest().cloned() || person.lists.len() != accepted;
        if started_anew.is_some() {
            self.own.removing.clear();
        }
        // A No ends with this device's own start-over too. One from elsewhere leaves it: a later
        // generation can be an old list, shown again.
        let own_start = started_anew.is_some() && !off("start_over_ends_refusal")
            || off("others_start_keeps_refusal")
                && mine
                && before.as_ref().is_some_and(|old| {
                    let new = self.people.get(&user).and_then(Person::newest);
                    new.is_some_and(|new| new.generation > old.generation)
                });
        if own_start && let Some(new) = self.people.get(&user).and_then(Person::newest) {
            self.own.refused.retain(|device| new.names(device));
        }
        if mine && !server.is_empty() && !off("start_list_goes") {
            self.drop_tasks(|action| matches!(action, Action::StartList { proof: false, .. }));
        }
        self.hand_back(&user, &server);
        for claim in contradicted {
            self.contradiction(&user, &claim.head, &claim.by);
        }
        if started_over && !off("new_list_has_line") {
            self.line(&user);
        } else if older && before.is_none() {
            // The first list seen of them is newer than what was named: that was never shown.
            self.older_named(&user);
        }
        if changed {
            let chats: Vec<_> = self
                .chats
                .iter()
                .filter(|(_, chat)| chat.rest.is_some() && (mine || chat.with == user))
                .map(|(id, _)| id.clone())
                .collect();
            for chat in chats {
                self.task(Action::FetchRecords { chat });
            }
        }
        if mine {
            self.stand(before, &held, over, server.is_empty(), now, clock);
        }
    }

    /// Step 5: what the server lacks of the accepted lists.
    fn hand_back(&mut self, user: &str, server: &[List]) {
        let mine = user == self.own.user;
        let top = server.iter().map(|list| list.generation).max().unwrap_or(0);
        let Some(person) = self.people.get(user) else {
            return;
        };
        let mut wanted = Vec::new();
        for list in &person.lists {
            match server
                .iter()
                .rev()
                .find(|theirs| theirs.generation == list.generation)
            {
                None => {
                    // Only a list that names this device.
                    let above = list.generation > top;
                    if mine
                        && (off("hand_back_only_listed")
                            || self.own.status == Status::Listed && list.names(&self.own.device))
                    {
                        wanted.push(Action::HandBackList {
                            head: list.head(),
                            proof: !server.is_empty() && above,
                        });
                    }
                }
                Some(theirs) => {
                    if list.contains(&theirs.head()) && theirs.entries.len() < list.entries.len() {
                        wanted.push(Action::HandBackEntries {
                            user: user.to_owned(),
                            head: list.head(),
                            from: theirs.entries.len() as u64,
                        });
                    }
                }
            }
        }
        self.drop_tasks(|action| {
            let ours = match action {
                Action::HandBackEntries { user: of, .. } => of == user,
                Action::HandBackList { .. } => mine,
                _ => false,
            };
            ours && !wanted.contains(action)
        });
        for action in wanted {
            self.task(action);
        }
    }

    /// 2.4, `BadList`.
    pub(super) fn bad_list(&mut self, user: String, too_new: bool) {
        self.person_entry(&user).too_new = too_new;
        self.drop_tasks(|action| matches!(action, Action::FetchLists { user: of } if *of == user));
    }
}
