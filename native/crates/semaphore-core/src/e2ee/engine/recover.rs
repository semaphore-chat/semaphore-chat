//! Coming back with my recovery key: the typed key lets this device onto my list, and opens the
//! older messages this device lacks.
//!
//! Nothing is signed, posted or sealed for a typed key unless the recovery entry on my list, as
//! checked, carries exactly its public keys and its consent to that list. The file says that
//! older messages are still to come (`reseal`) before anything is posted; the key itself is only
//! ever in memory. It is dropped once nothing is missing, at signing out, when this device is
//! stopped or the key is off the list, and with the run. Typing it again goes on from there.
//!
//! An entry is sent only by the tap. A post with no known outcome is not sent again by itself:
//! the list says whether it arrived, and typing the key again sends it if it did not.

use semaphore_e2ee::rules::{Answer, ConsentFact, Event, Head, Status};
use semaphore_e2ee::{ListError, RecoveryKey, Role, Subject, device_id};
use semaphore_wire::types as wire;

use super::devices::{entries_from, id_text};
use super::taps::{TAP_CALL, is_conflict, maybe_taken, within};
use super::{RetryKey, Run, user_id};
use crate::e2ee::account;
use crate::e2ee::tap::Claim;
use crate::model::{E2eeAnswer, E2eeOlder, E2eePhase};

/// A typed recovery key in use.
pub(super) struct Recovering {
    pub(super) key: Box<RecoveryKey>,
    /// The device id of its entry.
    id: String,
}

/// A typed key that my list names.
pub(super) struct Checked {
    id: String,
    /// This device is not on the list yet.
    add: bool,
}

impl Run<'_> {
    /// Whether `key` is the recovery key of my list as it is. [`E2eeAnswer::Replaced`] if not.
    pub(super) fn check_recovery(&self, key: &RecoveryKey) -> Result<Checked, E2eeAnswer> {
        let failed = E2eeAnswer::Failed;
        let replaced = E2eeAnswer::Replaced;
        let list = self.own_list().ok_or(failed)?;
        let user = user_id(self.who.user()).ok_or(failed)?;
        let sign = key.signing_key(user).public();
        let seal = key.seal_secret(user).public();
        let id = id_text(&sign);
        let named = list
            .active()
            .iter()
            .any(|s| s.role == Role::Recovery && s.sign == sign && s.seal == seal);
        if !named || self.unwanted(&id) {
            return Err(replaced);
        }
        let consent = list.consent_of(device_id(&sign)).ok_or(replaced)?;
        let consent_for = ConsentFact::of(list, Role::Recovery, &sign, &seal, &consent);
        let mut held = self.device.clone().ok_or(failed)?;
        let asked = held.apply(Event::Recovery {
            device: id.clone(),
            consent_for: consent_for.ok_or(replaced)?,
        });
        match asked {
            Answer::UseRecovery { add } => Ok(Checked { id, add }),
            _ => Err(replaced),
        }
    }

    /// The request that puts this device on my list, signed by the recovery key, and in the same
    /// request takes `remove` off it.
    fn join_body(
        &self,
        key: &RecoveryKey,
        remove: Option<&str>,
    ) -> Result<wire::AddEeListEntriesDto, E2eeAnswer> {
        let failed = E2eeAnswer::Failed;
        let list = self.own_list().ok_or(failed)?;
        let user = user_id(self.who.user()).ok_or(failed)?;
        let signer = key.signing_key(user);
        let mut next = list.clone();
        if let Some(remove) = remove {
            let subject = next
                .active()
                .iter()
                .find(|s| s.role == Role::App && id_text(&s.sign) == remove)
                .copied()
                .ok_or(E2eeAnswer::Stale)?;
            next.append_remove(&signer, subject, &[])
                .map_err(|_| failed)?;
        }
        let keys = self.device.as_ref().and_then(|d| d.keys()).ok_or(failed)?;
        let (mine, seal) = (keys.signing_key(), keys.seal_secret().public());
        let subject = Subject {
            sign: mine.public(),
            seal,
            role: Role::App,
        };
        let consent = mine.consent(user, list.identity(), Role::App, &seal);
        next.append_add(&signer, subject, consent, &[])
            .map_err(|error| match error {
                ListError::TooManyAppDevices => E2eeAnswer::Full,
                _ => failed,
            })?;
        entries_from(&next, list.number() + 1).ok_or(failed)
    }

    /// Stored before the first post, so that every stop after this is said.
    async fn store_reseal(&mut self, id: &str) -> bool {
        let Some(mut next) = self.device.clone() else {
            return false;
        };
        if next.reseal() == Some(id) {
            return true;
        }
        next.set_reseal(Some(id.to_owned()));
        self.commit(account::save(next)).await
    }

    /// Holds the key for the older messages, which start from the newest.
    fn hold_recovery(&mut self, key: Box<RecoveryKey>, id: String) {
        self.recovering = Some(Recovering { key, id });
        self.history.forget();
        self.retries.done(RetryKey::Reseal);
    }

    pub(super) async fn recover(
        &mut self,
        key: Box<RecoveryKey>,
        remove: Option<String>,
        claim: &Claim,
    ) -> E2eeAnswer {
        if !self.keys_usable() {
            return E2eeAnswer::Failed;
        }
        self.typed = user_id(self.who.user()).map(|user| id_text(&key.signing_key(user).public()));
        let read = self.read_me(TAP_CALL).await;
        self.typed = None;
        if read.is_err() {
            return E2eeAnswer::Failed;
        }
        // A new key that was sent is settled first.
        if self
            .core
            .read(|state| state.e2ee.recovery().sent().is_some())
        {
            return E2eeAnswer::Underway;
        }
        if self.bad_list {
            return E2eeAnswer::Failed;
        }
        if remove.as_deref().is_some_and(|id| self.moving_from(id)) {
            return E2eeAnswer::StillMoving;
        }
        if !matches!(self.status(), Some(Status::Waiting | Status::Listed)) {
            return E2eeAnswer::Stale;
        }
        // A device that waits speaks for no list yet.
        let listed = self.status() == Some(Status::Listed);
        if listed && !self.device.as_ref().is_some_and(|d| d.state.vouches()) {
            return E2eeAnswer::Doubt;
        }
        let mut claimed = false;
        // A post with no answer may be stored.
        let mut unknown = None;
        let (mut conflicts, mut lost) = (0, 0);
        loop {
            let checked = match self.check_recovery(&key) {
                Ok(checked) => checked,
                Err(answer) => return answer,
            };
            let body = match checked.add {
                true => match self.join_body(&key, remove.as_deref()) {
                    Ok(body) => Some(body),
                    Err(answer) => return answer,
                },
                false => None,
            };
            if !claimed {
                if !claim.claim() {
                    return E2eeAnswer::Failed;
                }
                claimed = true;
                // A key made and not typed back is dropped: one recovery key at a time.
                self.core.read(|state| state.e2ee.recovery().clear());
            }
            if !self.store_reseal(&checked.id).await {
                return E2eeAnswer::Failed;
            }
            let Some(body) = body else {
                self.hold_recovery(key, checked.id);
                return E2eeAnswer::Taken;
            };
            if self.suspended() {
                break;
            }
            let user = self.who.user().to_owned();
            let call = self
                .backend
                .e2ee_controller_add_entries(&self.key.session, user, body);
            let sent = within(TAP_CALL, call).await;
            let read = self.read_me(TAP_CALL).await.is_ok();
            // The list decides, whatever the answer was.
            if read && self.status() == Some(Status::Listed) {
                continue;
            }
            match sent {
                // Taken by the server, and not seen on the list.
                Ok(_) => {
                    unknown = Some(checked.id);
                    break;
                }
                Err(error) if is_conflict(&error) => {
                    conflicts += 1;
                    if !read || conflicts > 1 {
                        break;
                    }
                }
                Err(error) if maybe_taken(&error) => {
                    unknown = Some(checked.id);
                    lost += 1;
                    if !read || lost > 1 {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        match unknown {
            // Read again by itself; if this device is on the list then, the work goes on.
            Some(id) => {
                self.need_sync = true;
                self.hold_recovery(key, id);
                E2eeAnswer::Underway
            }
            None => E2eeAnswer::Failed,
        }
    }

    /// Lets the key go once it has no use: this device is stopped or its keys can't be had, or
    /// the list no longer names the key.
    pub(super) fn drop_stale_recovery(&mut self) {
        let Some(held) = &self.recovering else {
            return;
        };
        // The account is being opened again: nothing is known.
        if self.device.is_none() || self.waiting_for_keys {
            return;
        }
        let here = self.ended.as_ref() != Some(&self.key.session.session)
            && self.keys_usable()
            && matches!(self.status(), Some(Status::Waiting | Status::Listed));
        let replaced = self.own_list().is_some()
            && matches!(self.check_recovery(&held.key), Err(E2eeAnswer::Replaced));
        if !here || replaced {
            self.drop_recovery();
        }
    }

    pub(super) fn drop_recovery(&mut self) {
        if self.recovering.take().is_some() {
            self.history.forget();
        }
    }

    /// The file's mark names a key that is not on my list (anymore): there is nothing to type
    /// for it, so it goes, and what had not come is said to be missing. A list that names it
    /// again is not waited for. While the key on the list is being typed the mark stays, to be
    /// moved to it.
    pub(super) async fn drop_stale_mark(&mut self) {
        if self.bad_list
            || !matches!(self.status(), Some(Status::Waiting | Status::Listed))
            || self.own_list().is_none()
        {
            return;
        }
        let on_list = self.recovery_on_list();
        if self.typed.is_some() && self.typed == on_list {
            return;
        }
        let Some(mut next) = self.device.clone() else {
            return;
        };
        if next
            .reseal()
            .is_none_or(|id| on_list.as_deref() == Some(id))
        {
            return;
        }
        next.set_reseal(None);
        next.set_own_older(true);
        self.commit(account::save(next)).await;
    }

    /// The wait for the recovery key is over: the file no longer says so, what was left out is
    /// kept, and a typed key is dropped. `finished`: whether a run that ended left some out;
    /// `None` where the server only listed nothing as lacking, which says nothing about what
    /// no device holds anymore. Only on a list read now that still names the key, as a list without it
    /// would leave keys out of what the server calls missing.
    pub(super) async fn recovered(&mut self, finished: Option<bool>) {
        if self.read_me(TAP_CALL).await.is_err() {
            self.retries.fail(RetryKey::Reseal);
            return;
        }
        let held =
            (self.recovering.as_ref()).is_none_or(|held| self.check_recovery(&held.key).is_ok());
        let on_list = self.recovery_on_list();
        let named = held
            && self
                .device
                .as_ref()
                .and_then(|device| device.reseal())
                .is_some_and(|id| on_list.as_deref() == Some(id));
        let Some(mut next) = self.device.clone() else {
            return;
        };
        if !named {
            self.retries.fail(RetryKey::Reseal);
            return;
        }
        next.set_own_older(finished.unwrap_or_else(|| next.own_older_missing()));
        next.set_reseal(None);
        if self.commit(account::save(next)).await {
            self.recovering = None;
            self.retries.done(RetryKey::Open);
            self.retries.done(RetryKey::Reseal);
        }
    }

    /// The key in use, or the one the list would need.
    pub(super) fn older_view(&self, phase: E2eePhase) -> Option<E2eeOlder> {
        if !matches!(phase, E2eePhase::Waiting | E2eePhase::Listed) {
            return None;
        }
        let device = self.device.as_ref()?;
        let listed = phase == E2eePhase::Listed;
        let mark = device.reseal();
        if mark.is_some() && self.arriving() {
            return Some(E2eeOlder::ComingBack);
        }
        // Before the moving: what the key holds is what making or removing one can lose.
        if mark.is_some_and(|mark| self.recovery_on_list().as_deref() == Some(mark)) {
            return Some(E2eeOlder::NeedsRecoveryKey);
        }
        if listed && device.reseal_old() {
            return Some(E2eeOlder::Moving);
        }
        if mark.is_some() || device.older_seen() {
            return None;
        }
        let missing = self.older_missing(&device.state.own().device);
        let some_missing = missing.filter(|_| listed)?;
        Some(E2eeOlder::Back { some_missing })
    }

    /// Closes what is said once the older messages are back.
    pub(super) async fn older_seen(&mut self, claim: &Claim) -> E2eeAnswer {
        let shown = self.keys_usable()
            && self.status() == Some(Status::Listed)
            && matches!(
                self.older_view(E2eePhase::Listed),
                Some(E2eeOlder::Back { .. })
            );
        let Some(mut next) = self.device.clone().filter(|_| shown) else {
            return E2eeAnswer::Stale;
        };
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        next.set_older_seen();
        if self.commit(account::save(next)).await {
            E2eeAnswer::Taken
        } else {
            E2eeAnswer::Failed
        }
    }

    /// Whether older messages are coming in with a typed key. Held work goes on only when the
    /// key is typed again, or something new happens.
    pub(super) fn arriving(&self) -> bool {
        self.status() == Some(Status::Listed)
            && self.recovering.is_some()
            && !self.retries.held(RetryKey::Reseal)
    }

    /// Whether the older messages a recovery key holds are to be asked about: the mark names the
    /// key on my list, and no key is typed. The answer is asked for once for each head of my
    /// list, and again after the server said something changed.
    pub(super) fn lacking_head(&self) -> Option<Head> {
        let device = self.device.as_ref()?;
        let mark = device.reseal()?;
        if self.recovering.is_some()
            || self.recovery_on_list().as_deref() != Some(mark)
            || !self.retries.due(RetryKey::Reseal)
        {
            return None;
        }
        let (_, head) = self.hand_over(&device.state.own().device)?;
        (self.history.asked.as_ref() != Some(&head)).then_some(head)
    }

    /// Whether `target` is this device, and the key in use still is my list's.
    pub(super) fn may_bring_back(&self, target: &str) -> bool {
        let own = self.device.as_ref().map(|d| &d.state.own().device);
        own.is_some_and(|own| own == target)
            && self.recovering.as_ref().is_some_and(|held| {
                self.check_recovery(&held.key)
                    .is_ok_and(|checked| checked.id == held.id && !checked.add)
            })
    }
}
