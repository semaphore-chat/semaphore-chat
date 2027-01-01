//! Ways out of a state in which this device can't go on, each carried out only by its tap, and
//! which of them the view names.
//!
//! Each writes in an order that leaves, after a stop anywhere, a state with a way out. Only one
//! of them destroys keys: deleting a secret that never reads, offered once a read failed, the
//! person asked to try again and it failed once more. A locked or absent store is never offered
//! that.

use semaphore_e2ee::rules::{Action, Answer, Event, Person, Status, StoppedBy};
use tokio::time::timeout;

use super::taps::TAP_CALL;
use super::{RetryKey, Run, finished};
use crate::e2ee::account::{self, NotSetUp, Pair, Plan, Write};
use crate::e2ee::store::StoreError;
use crate::e2ee::tap::Claim;
use crate::e2ee::words;
use crate::model::{E2eeAnswer, E2eeOlder, E2eePhase, E2eeStopped, E2eeUnavailable, E2eeWayOut};

use super::taps::TAP_KEYS;
use crate::e2ee::account::Stop;

/// Whether the secret store never reads here, as far as this run has seen.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Unreadable {
    #[default]
    No,
    /// A read failed, and not as a locked store does.
    Failed,
    /// The person asked to try again.
    Asked,
    /// It failed once more.
    Again,
}

impl Unreadable {
    /// What a read of the secret came to; `failed`: a failure that is not a lock's.
    pub(super) fn read(self, failed: bool) -> Self {
        match (failed, self) {
            (false, _) => Self::No,
            (true, Self::Asked | Self::Again) => Self::Again,
            (true, _) => Self::Failed,
        }
    }

    pub(super) fn asked(self) -> Self {
        match self {
            Self::Failed => Self::Asked,
            other => other,
        }
    }
}

impl Plan {
    fn deletes_secret(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step.write, Write::DeleteSecret))
    }
}

/// My own list's claims, if it is in doubt.
fn claimed<'a>(run: &'a Run<'_>) -> Option<&'a Person> {
    let state = &run.device.as_ref()?.state;
    let person = state.person(&state.own().user)?;
    (!person.claims.is_empty() || person.claims_over).then_some(person)
}

impl Run<'_> {
    /// What "Use the devices the server has now" is drawn from, as one text.
    pub(super) fn doubt(&self) -> Option<String> {
        let person = claimed(self)?;
        let head = person.newest().map(|list| list.head());
        let claims: Vec<_> = person.claims.iter().map(|claim| &claim.head).collect();
        let offered = person.offered.as_ref().map(|list| list.head());
        serde_json::to_string(&(head, claims, person.claims_over, offered)).ok()
    }

    /// Whether the secret never reads: the only state in which keys are offered to be deleted.
    fn never_reads(&self) -> bool {
        let here = match self.held {
            Some(Stop::KeysUnreadable(error)) => error == StoreError::Failed,
            Some(_) => false,
            None => self.device.is_none() && self.problem == Some(E2eeUnavailable::KeysUnreadable),
        };
        here && self.unreadable == Unreadable::Again
    }

    /// The buttons for this phase, in order.
    pub(super) fn ways_out(&self, phase: E2eePhase) -> Vec<E2eeWayOut> {
        use E2eeUnavailable as U;
        use E2eeWayOut as W;
        if self.never_reads() {
            return vec![W::SetUpAgain { deletes_keys: true }];
        }
        match phase {
            E2eePhase::Waiting => {
                let key = !self.bad_list && self.recovery_on_list().is_some();
                let key = key.then_some(W::UseRecoveryKey);
                key.into_iter().chain([W::StartOver]).collect()
            }
            E2eePhase::Stopped(E2eeStopped::StartedOver) => vec![W::ThatWasMe, W::StartOver],
            E2eePhase::Stopped(E2eeStopped::Forked) => vec![W::UseServerDevices, W::StartOver],
            E2eePhase::Listed if claimed(self).is_some() => vec![W::UseServerDevices],
            E2eePhase::Listed if self.older_view(phase) == Some(E2eeOlder::NeedsRecoveryKey) => {
                vec![W::UseRecoveryKey]
            }
            E2eePhase::Unavailable(U::KeysMissing | U::StateMissing | U::StateDamaged) => {
                vec![W::SetUpAgain {
                    deletes_keys: false,
                }]
            }
            _ => Vec::new(),
        }
    }

    /// Whether an earlier device of this one, whose key is kept, is still on my list.
    pub(super) fn old_entry_on_list(&self) -> bool {
        self.device
            .as_ref()
            .is_some_and(|held| held.old_ids().iter().any(|id| self.on_list(id)))
    }

    /// Whether `device` is an entry whose messages are still being moved to this device's new
    /// keys. It stays on the list until they are: the server drops what was sealed to an entry
    /// that was taken off.
    pub(super) fn moving_from(&self, device: &str) -> bool {
        self.device
            .as_ref()
            .is_some_and(|held| held.reseal_old() && held.old_ids().iter().any(|id| id == device))
            && self.on_list(device)
    }

    /// What to say about an entry that [`Self::moving_from`] keeps. A device that waits moves
    /// nothing yet.
    pub(super) fn moving_words(&self) -> &'static str {
        if self.status() == Some(Status::Waiting) {
            words::OLDER_MOVE_WAITS
        } else {
            words::OLDER_MOVING
        }
    }

    /// With no earlier device of this one left on my list, there is nothing the server would
    /// give to be moved, and what had not moved is said to be missing.
    pub(super) async fn drop_stale_move(&mut self) {
        let vouched = (self.device.as_ref()).is_some_and(|held| held.state.vouches());
        if self.bad_list || !vouched || self.own_list().is_none() || self.old_entry_on_list() {
            return;
        }
        let Some(mut next) = self.device.clone() else {
            return;
        };
        if next.reseal_old() {
            next.set_reseal_old(false);
            next.set_own_older(true);
            self.commit(account::save(next)).await;
        }
    }

    /// Nothing this device's earlier keys could open is missing anymore, as far as a list read
    /// now says.
    pub(super) async fn moved(&mut self, missing: bool) {
        if self.read_me(TAP_CALL).await.is_err() {
            self.retries.fail(RetryKey::Old);
            return;
        }
        let vouched = (self.device.as_ref()).is_some_and(|held| held.state.vouches());
        let Some(mut next) = self.device.clone() else {
            return;
        };
        // With the old entry gone meanwhile, the reading has said so already.
        if !next.reseal_old() {
            return;
        }
        if !vouched {
            self.retries.fail(RetryKey::Old);
            return;
        }
        next.set_own_older(missing);
        next.set_reseal_old(false);
        if self.commit(account::save(next)).await {
            self.retries.done(RetryKey::Open);
            self.retries.done(RetryKey::Old);
        }
    }

    /// New keys that were asked for and could not be made are tried again.
    fn retry_new_keys(&mut self) {
        if let Some(task) = self.task_where(|a| matches!(a, Action::NewKeys { .. })) {
            self.problem = None;
            self.retries.done(RetryKey::Open);
            self.retries.done(RetryKey::Task(task.id));
        }
    }

    pub(super) async fn that_was_me(&mut self, claim: &Claim) -> E2eeAnswer {
        if !self.keys_usable() || self.read_me(TAP_CALL).await.is_err() {
            return E2eeAnswer::Failed;
        }
        let stopped_by = (self.device.as_ref()).and_then(|held| held.state.stopped_by());
        if self.status() != Some(Status::Stopped) || stopped_by != Some(StoppedBy::StartedOver) {
            return E2eeAnswer::Stale;
        }
        // Without room for the old key, nothing is replaced.
        if !self.can_keep_old_keys() || !claim.claim() {
            return E2eeAnswer::Failed;
        }
        if !self.change(Event::TapThatWasMe).await {
            return E2eeAnswer::Failed;
        }
        self.retry_new_keys();
        E2eeAnswer::Taken
    }

    pub(super) async fn use_server_devices(&mut self, seen: String, claim: &Claim) -> E2eeAnswer {
        if !self.keys_usable() || self.read_me(TAP_CALL).await.is_err() {
            return E2eeAnswer::Failed;
        }
        if !matches!(self.status(), Some(Status::Listed | Status::Stopped))
            || self.doubt().as_ref() != Some(&seen)
        {
            return E2eeAnswer::Stale;
        }
        let stopped = self.status() == Some(Status::Stopped);
        if stopped && !self.can_keep_old_keys() {
            return E2eeAnswer::Failed;
        }
        let Some(person) = claimed(self) else {
            return E2eeAnswer::Stale;
        };
        let event = Event::TapUseServerDevices {
            user: self.who.user().to_owned(),
            head: person.newest().map(|list| list.head()),
            claims: person.claims.iter().map(|c| c.head.clone()).collect(),
            claims_over: person.claims_over,
            offered: person.offered.as_ref().map(|list| list.head()),
            message: None,
        };
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        match self.answer_to(event).await {
            Some(Answer::None) => {
                self.retry_new_keys();
                E2eeAnswer::Taken
            }
            Some(Answer::Stale) => E2eeAnswer::Stale,
            _ => E2eeAnswer::Failed,
        }
    }

    /// Drops what is in memory, so that the account is opened from its stores at once.
    fn reopen(&mut self) {
        self.forget();
        self.problem = None;
        self.secret_off = false;
        self.retries.done(RetryKey::Open);
    }

    /// "Set up again": decided from both stores as they are read now, never from what is in
    /// memory.
    pub(super) async fn set_up_again(&mut self, claim: &Claim) -> E2eeAnswer {
        if self.ended.as_ref() == Some(&self.key.session.session) {
            return E2eeAnswer::Stale;
        }
        // A read or a write is under way, which may be waiting for its person.
        if self.secret.is_some() {
            return E2eeAnswer::Failed;
        }
        let offered = self.never_reads();
        let plan = match self.plan_set_up(offered).await {
            Ok(plan) => plan,
            Err(NotSetUp::Stale) => {
                self.reopen();
                return E2eeAnswer::Stale;
            }
            Err(NotSetUp::Failed) => return E2eeAnswer::Failed,
        };
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        let deletes = plan.deletes_secret();
        let mut answer = self.carry_out_set_up(plan).await;
        // With the unreadable keys gone, the same tap goes on to make new ones.
        if deletes && answer == E2eeAnswer::Taken {
            answer = match self.plan_set_up(false).await {
                Ok(plan) => self.carry_out_set_up(plan).await,
                // Nothing is left to do here: the opening that follows makes the first keys.
                Err(NotSetUp::Stale) => E2eeAnswer::Taken,
                Err(NotSetUp::Failed) => E2eeAnswer::Failed,
            };
        }
        if answer == E2eeAnswer::Taken {
            self.unreadable = Unreadable::No;
            self.retries.done(RetryKey::Open);
        }
        answer
    }

    async fn plan_set_up(&mut self, delete_keys: bool) -> Result<Plan, NotSetUp> {
        let Ok(file) = self.store.read_file().await else {
            return Err(NotSetUp::Failed);
        };
        let Ok(secret) = timeout(TAP_KEYS, self.store.read_secret()).await else {
            return Err(NotSetUp::Failed);
        };
        let pair = Pair::random().map_err(|_| NotSetUp::Failed)?;
        account::set_up_again(&self.who, file, secret, pair, delete_keys)
    }

    async fn carry_out_set_up(&mut self, plan: Plan) -> E2eeAnswer {
        self.reopen();
        self.write_keys(plan);
        let Ok(kept) = timeout(TAP_KEYS, finished(&mut self.secret)).await else {
            self.reopen();
            return E2eeAnswer::Underway;
        };
        self.apply_kept(kept).await;
        if self.problem.is_some() {
            return E2eeAnswer::Failed;
        }
        E2eeAnswer::Taken
    }
}
