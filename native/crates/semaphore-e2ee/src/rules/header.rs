//! 2.5: what a header says.

use super::facts::HeaderData;
use super::off;
use super::{Action, Point, State};
use crate::Role;

impl State {
    /// 2.5, `Header`, steps 1 to 5.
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
        if header.user != self.own.user {
            self.meet(&header.user);
        }
        let Some(person) = self.people.get(&header.user) else {
            return;
        };
        // A device that is not active on the list gone by counts for its record, not for heads.
        // One on an accepted list of a later generation is not left behind.
        let current = person.newest().is_some_and(|newest| {
            newest.app_active(&header.device)
                || person.lists.iter().any(|list| {
                    list.generation > newest.generation
                        && list.app_active(&header.device)
                        && !off("later_device_names_heads")
                })
        }) || off("heads_only_from_active");
        // Step 2: the writer's own head. The record is taken before this step can end.
        let Some(list) = person.lists.iter().find(|list| list.contains(&own_head)) else {
            if !off("record_before_end") {
                self.chat_entry(&header.chat, &header.with);
                self.named_record(&header.chat, &header.record);
            }
            if current {
                self.heard(&header.user, &own_head, &header.user);
            }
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
        for (user, head) in header.heads.iter().filter(|_| current) {
            if off("both_heads") && *user != header.user {
                continue;
            }
            let longer = self
                .person(user)
                .and_then(|person| person.newest())
                .is_none_or(|list| head.after(&list.head()));
            if off("contradiction_by_anyone") && *user != header.user && !longer {
                continue;
            }
            self.heard(user, head, &header.user);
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
}
