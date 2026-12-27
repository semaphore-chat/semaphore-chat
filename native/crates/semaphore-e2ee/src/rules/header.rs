//! 2.5: what a header says.

use super::facts::HeaderData;
use super::off;
use super::{Action, Point, State, Status, Tell, bump};
use crate::Role;

/// How long after this device learned of a removal a message may still name the list before it.
const REMOVAL_GRACE: u64 = 5 * 60;

impl State {
    /// 2.5, `Header`, steps 1 to 6.
    pub(super) fn header(&mut self, header: HeaderData) {
        let Some(person) = self.people.get(&header.user) else {
            return;
        };
        let named = person.lists.iter().any(|list| list.names(&header.device));
        let Some(own_head) = header.heads.get(&header.user).cloned() else {
            return;
        };
        if !named || header.record.number == 0 {
            return;
        }
        // Step 2: the writer's own head.
        let Some(list) = person.lists.iter().find(|list| list.contains(&own_head)) else {
            let Some(top) = person.newest().map(|list| list.head()) else {
                return;
            };
            if own_head.generation < top.generation {
                return;
            }
            if own_head.after(&top) {
                self.person_entry(&header.user).claim(&own_head);
            } else {
                self.forked(&header.user);
            }
            self.task(Action::FetchLists { user: header.user });
            return;
        };
        // Step 3.
        let app = list
            .active_at(own_head.number)
            .get(header.device.as_str())
            .is_some_and(|entry| entry.role == Role::App);
        if !app {
            return;
        }
        // Step 4.
        self.chat_entry(&header.chat, &header.with);
        self.named_record(&header.chat, &header.record);
        // Step 5: both heads.
        for (user, head) in &header.heads {
            if off("both_heads") && *user != header.user {
                continue;
            }
            let person = self.person_entry(user);
            let newer = person.newest().is_some_and(|list| head.after(&list.head()));
            if newer && !person.knows(head) {
                person.claim(head);
                self.task(Action::FetchLists { user: user.clone() });
            }
        }
        // Step 6: the hint.
        let me = &self.own.user;
        let Some(removal) = &mut self.own.removal else {
            return;
        };
        let before_removal = header.heads.get(me).is_some_and(|head| {
            head.generation == removal.generation && head.number < removal.number
        });
        if header.user != *me
            && header.newest
            && before_removal
            && header.at > removal.at.saturating_add(REMOVAL_GRACE)
            && !removal.hinted.contains(&header.chat)
        {
            removal.hinted.push(header.chat.clone());
            self.tell(Tell::RemovedHint { chat: header.chat });
        }
    }

    /// Step 4, for a header and for the note alike: the chat was shown to be encrypted.
    pub(super) fn named_record(&mut self, chat: &str, record: &Point) {
        let Some(entry) = self.chats.get_mut(chat) else {
            return;
        };
        if entry.holds(record) {
            return;
        }
        entry.was_on = true;
        if !off("header_ends_let_go") {
            entry.let_go = false;
        }
        if record.number > entry.records.len() as u64
            && entry
                .named
                .as_ref()
                .is_none_or(|named| record.number > named.number)
        {
            entry.named = Some(record.clone());
        }
        self.task(Action::FetchRecords {
            chat: chat.to_owned(),
        });
    }

    /// Proof that the list of `user` forked. An open claim stays.
    fn forked(&mut self, user: &str) {
        let mine = user == self.own.user;
        let person = self.person_entry(user);
        person.restarts = bump(person.restarts);
        let count = person.restarts;
        if !mine {
            self.tell(Tell::StartedOver {
                user: user.to_owned(),
                count,
            });
        } else if self.own.status == Status::Listed {
            self.stop();
        }
    }
}
