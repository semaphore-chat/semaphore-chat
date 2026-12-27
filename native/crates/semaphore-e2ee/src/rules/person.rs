//! 2.4: a person's lists.

use super::cap;
use super::off;
use super::{Action, Entry, Head, List, ListFact, MAX_LISTS, Person, State, Status, Tell, bump};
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
    /// The list this device goes by.
    pub fn newest(&self) -> Option<&List> {
        self.lists.last()
    }

    pub(super) fn knows(&self, head: &Head) -> bool {
        self.lists.iter().any(|list| list.contains(head))
    }

    /// Keep the higher claim.
    pub(super) fn claim(&mut self, head: &Head) {
        if self.claimed.as_ref().is_none_or(|claim| head.after(claim)) {
            self.claimed = Some(head.clone());
        }
    }

    fn keep(&mut self) {
        let over = self.lists.len().saturating_sub(cap(MAX_LISTS));
        self.lists.drain(..over);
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

    /// Step 4: settle the claim. A list that reaches the claimed place with something else there
    /// contradicts it: true. So does a newest list beside the one that holds the claim: this
    /// person started over since.
    fn settle(&mut self) -> bool {
        let Some(claim) = self.claimed.clone() else {
            return false;
        };
        if self.knows(&claim) {
            self.claimed = None;
            return !off("claim_on_newest")
                && !self.newest().is_some_and(|list| list.contains(&claim));
        }
        let reached = self.newest().is_some_and(|list| !claim.after(&list.head()));
        if reached {
            self.claimed = None;
        }
        reached
    }
}

impl State {
    pub(super) fn person_entry(&mut self, user: &str) -> &mut Person {
        self.people.entry(user.to_owned()).or_default()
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
        if person.settle() && !over {
            person.restarts = bump(person.restarts);
            over = true;
        }
        let restarts = person.restarts;
        let changed = before != person.newest().cloned() || person.lists.len() != accepted;
        self.hand_back(&user, &server);
        if over && !mine {
            self.tell(Tell::StartedOver {
                user: user.clone(),
                count: restarts,
            });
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
            self.stand(before, over, server.is_empty(), now, clock);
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
                    // Only a list this device is listed on, or, for an older generation than
                    // the server's newest, while it is listed on the newest one here.
                    let above = list.generation > top;
                    let on = if above { Some(list) } else { person.newest() };
                    if mine
                        && (off("hand_back_only_listed")
                            || self.own.status == Status::Listed
                                && on.is_some_and(|on| on.app_active(&self.own.device)))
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
