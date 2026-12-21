//! Presence status the fake server reports: `bulk` and the `userOnline`/`userOffline` events.
//!
//! As the scenario's other presence rule: `me` and anyone with a status line is online, everyone
//! else is offline. Tests move anyone with [`set_status`] (or [`FakeServer::set_idle`]).

use crate::scenario::Scenario;
use crate::{Inner, lock};
use semaphore_wire::enums::PresenceStatus;
use serde_json::json;
use std::collections::BTreeMap;

pub(crate) struct Presence {
    /// Every known user's status, seeded from the scenario.
    statuses: BTreeMap<String, PresenceStatus>,
}

impl Presence {
    pub fn seed(scenario: &Scenario) -> Self {
        let mut statuses = BTreeMap::new();
        statuses.insert(scenario.me.id.clone(), PresenceStatus::Online);
        for user in &scenario.users {
            let status = if user.status.is_some() {
                PresenceStatus::Online
            } else {
                PresenceStatus::Offline
            };
            statuses.insert(user.id.clone(), status);
        }
        Self { statuses }
    }

    pub fn set(&mut self, user_id: &str, status: PresenceStatus) -> PresenceStatus {
        self.statuses
            .insert(user_id.to_owned(), status)
            .unwrap_or(PresenceStatus::Offline)
    }

    /// The online ids (idle included) and the subset that is idle, in id order.
    pub fn bulk(&self) -> (BTreeMap<String, bool>, Vec<String>) {
        let mut presence = BTreeMap::new();
        let mut idle = Vec::new();
        for (user_id, status) in &self.statuses {
            match status {
                PresenceStatus::Online => {
                    presence.insert(user_id.clone(), true);
                }
                PresenceStatus::Idle => {
                    presence.insert(user_id.clone(), true);
                    idle.push(user_id.clone());
                }
                _ => {}
            }
        }
        (presence, idle)
    }
}

/// Sets a user's status and broadcasts the matching presence event, with its `status`, when it
/// changes. Returns whether it changed.
pub(crate) fn set_status(inner: &Inner, user_id: &str, status: PresenceStatus) -> bool {
    let previous = lock(&inner.presence).set(user_id, status.clone());
    if previous == status {
        return false;
    }
    let payload = json!({ "userId": user_id, "status": status.as_str() });
    match status {
        PresenceStatus::Offline => inner.broadcast("userOffline", payload),
        _ => inner.broadcast("userOnline", payload),
    }
    true
}
