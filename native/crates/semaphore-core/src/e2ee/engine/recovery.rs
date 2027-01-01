//! My recovery key: making one, replacing it and taking it off the list.
//!
//! A new key is a [`Draft`] in memory until its entry is on my list: nothing is sent before the
//! person has typed its last two groups back, and then the old key's removal and the new one's
//! entry go in one request. The rules take the list from there, and have older messages sealed to
//! the new key. Only the draft's public parts leave this module, and the key once, to be shown.
//!
//! A draft that was sent stays, and is tried again, until the list shows where it stands: it can
//! be dropped or replaced only before it is sent, or once the server has refused it for good and
//! the list read after that doesn't have it.

use std::fmt;
use std::time::Duration;

use semaphore_e2ee::rules::{Action, Answer, Event, Status};
use semaphore_e2ee::{DeviceId, RecoveryKey, Role, SigningKey, Subject, UserId};
use semaphore_wire::types as wire;
use tokio::sync::oneshot;
use tokio::time::Instant;
use zeroize::Zeroizing;

use super::devices::{entries_from, id_text};
use super::taps::{TAP_CALL, is_conflict, maybe_taken, within};
use super::{Answered, Refusal, RetryKey, Run, answered, newest_own, refusal, user_id};
use crate::backend::E2eeCallError;
use crate::e2ee::account;
use crate::e2ee::tap::{Claim, Shown};
use crate::model::{E2eeAnswer, E2eePhase, E2eeRecovery, E2eeRecoveryOlder, RecoveryText};

/// The characters of the last two groups.
const CHECKED: usize = 8;

struct Draft {
    number: u64,
    key: RecoveryKey,
    /// The recovery key the person was told this one would end.
    replaces: Option<String>,
    /// The device id of the new key's entry.
    id: String,
    /// A request with it was made, so it is sent until the list shows where it stands.
    sent: bool,
    /// The server refused it for good; the next reading of the list decides.
    refused: bool,
}

/// The recovery key being made. At most one.
#[derive(Default)]
pub(in crate::e2ee) struct Drafts {
    /// How many were made: a draft's number is never used again.
    made: u64,
    draft: Option<Box<Draft>>,
    /// The draft whose key was last seen on the list, and its entry's device id.
    on: Option<(u64, String)>,
}

impl fmt::Debug for Drafts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Recovery(..)")
    }
}

impl Drafts {
    fn get(&mut self, number: u64) -> Option<&mut Draft> {
        self.draft
            .as_deref_mut()
            .filter(|draft| draft.number == number)
    }

    /// The draft that was sent and is not settled.
    pub(super) fn sent(&self) -> Option<u64> {
        let draft = self.draft.as_ref().filter(|draft| draft.sent)?;
        Some(draft.number)
    }

    /// Marks the draft as sent, right before its request. False if it is not there anymore.
    fn send(&mut self, number: u64) -> bool {
        let Some(draft) = self.get(number) else {
            return false;
        };
        draft.sent = true;
        draft.refused = false;
        true
    }

    /// Nothing of it is on the server: it waits for the person again.
    fn unsend(&mut self, number: u64) {
        if let Some(draft) = self.get(number) {
            draft.sent = false;
            draft.refused = false;
        }
    }

    /// Drops a draft that was not sent. [`E2eeAnswer::Underway`] for one that was: it stays.
    pub(in crate::e2ee) fn cancel(&mut self, number: u64) -> E2eeAnswer {
        match self.get(number).map(|draft| draft.sent) {
            None => E2eeAnswer::Stale,
            Some(true) => E2eeAnswer::Underway,
            Some(false) => {
                self.draft = None;
                E2eeAnswer::Taken
            }
        }
    }

    pub(in crate::e2ee) fn clear(&mut self) {
        self.draft = None;
        self.on = None;
    }
}

/// Where a draft stands against my accepted list.
enum Stands {
    /// Its key is on it. The draft is dropped.
    On,
    /// Dropped or canceled, or the recovery key on the list is not the one it would replace,
    /// or its own key was on the list and was taken off again.
    Gone,
    Open,
}

/// Whether `typed` is the last two groups of `shown`, read as a recovery key is.
fn last_groups_match(shown: &str, typed: &str) -> bool {
    let read = |text: &str| {
        let mut out = Zeroizing::new(String::with_capacity(text.len()));
        out.extend(text.chars().filter(|c| !matches!(c, ' ' | '-')).map(|c| {
            match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            }
        }));
        out
    };
    let (shown, typed) = (read(shown), read(typed));
    typed.len() == CHECKED && shown.ends_with(typed.as_str())
}

/// What a confirm answers that did not see the key on the list.
fn not_done(unknown: bool) -> E2eeAnswer {
    if unknown {
        E2eeAnswer::Underway
    } else {
        E2eeAnswer::Failed
    }
}

impl Run<'_> {
    /// The recovery key on my accepted list.
    pub(super) fn recovery_on_list(&self) -> Option<String> {
        let mut found = None;
        for entry in &newest_own(&self.device.as_ref()?.state)?.entries {
            if entry.role != Role::Recovery {
                continue;
            }
            if entry.kind == semaphore_e2ee::Kind::Add {
                found = Some(entry.device.clone());
            } else if found.as_ref() == Some(&entry.device) {
                found = None;
            }
        }
        found
    }

    pub(super) fn is_recovery_key(&self, device: &str) -> bool {
        self.device
            .as_ref()
            .and_then(|held| newest_own(&held.state))
            .is_some_and(|list| {
                list.entries
                    .iter()
                    .any(|entry| entry.device == device && entry.role == Role::Recovery)
            })
    }

    /// Whether the rules let a recovery key be made here now.
    fn may_change_recovery(&self) -> bool {
        self.keys_usable()
            && self.status() == Some(Status::Listed)
            && self
                .device
                .as_ref()
                .is_some_and(|held| held.state.vouches())
    }

    pub(super) fn recovery_view(&self, phase: E2eePhase) -> E2eeRecovery {
        if phase != E2eePhase::Listed || !self.may_change_recovery() {
            return E2eeRecovery::Unavailable;
        }
        if self
            .core
            .read(|state| state.e2ee.recovery().sent().is_some())
        {
            return E2eeRecovery::TurningOn;
        }
        let Some(id) = self.recovery_on_list() else {
            return E2eeRecovery::None {
                offer: self.offers_recovery(),
            };
        };
        let saving = self
            .task_where(|a| matches!(a, Action::SealHistory { device } if *device == id))
            .is_some();
        if saving {
            return E2eeRecovery::Saving { id };
        }
        let older = match self.older_missing(&id) {
            Some(false) => E2eeRecoveryOlder::All,
            Some(true) => E2eeRecoveryOlder::SomeMissing,
            None => E2eeRecoveryOlder::Unknown,
        };
        let can_add_older = older != E2eeRecoveryOlder::All && self.hand_over(&id).is_some();
        E2eeRecovery::On {
            id,
            older,
            can_add_older,
        }
    }

    /// Whether to ask once for a recovery key: after the first encrypted message, and not after
    /// "Later".
    fn offers_recovery(&self) -> bool {
        // No encrypted message is sent yet; sending one is what will set this.
        let sent_encrypted = false;
        sent_encrypted
            && self
                .device
                .as_ref()
                .is_some_and(|held| !held.recovery_later())
    }

    /// A draft lives only while this device is on its list.
    pub(super) fn drop_stale_draft(&self) {
        let ended = self.ended.as_ref() == Some(&self.key.session.session);
        if ended || self.status().is_some_and(|status| status != Status::Listed) {
            self.core.read(|state| state.e2ee.recovery().clear());
        }
    }

    pub(super) async fn recovery_make(
        &mut self,
        shown: oneshot::Sender<Shown>,
        claim: &Claim,
    ) -> E2eeAnswer {
        let read = self.keys_usable() && self.read_me(TAP_CALL).await.is_ok();
        // One that was sent is settled first.
        if self
            .core
            .read(|state| state.e2ee.recovery().sent().is_some())
        {
            return E2eeAnswer::Underway;
        }
        if !read {
            return E2eeAnswer::Failed;
        }
        if self.status() != Some(Status::Listed) {
            return E2eeAnswer::Stale;
        }
        if !self.may_change_recovery() {
            return E2eeAnswer::Doubt;
        }
        // The key in use stays the list's while its messages are arriving.
        if self.arriving() {
            return E2eeAnswer::Underway;
        }
        let Some(user) = user_id(self.who.user()) else {
            return E2eeAnswer::Failed;
        };
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        let mut random = |out: &mut [u8]| getrandom::fill(out).expect("the system's random source");
        let key = RecoveryKey::new(&mut random);
        let text = key.shown();
        let id = id_text(&key.signing_key(user).public());
        let replaces = self.recovery_on_list();
        let replacing = replaces.is_some();
        let draft = self.core.read(|state| {
            let mut drafts = state.e2ee.recovery();
            drafts.made += 1;
            let number = drafts.made;
            drafts.draft = Some(Box::new(Draft {
                number,
                key,
                replaces,
                id,
                sent: false,
                refused: false,
            }));
            number
        });
        let sent = shown.send(Shown {
            draft,
            key: RecoveryText::new(text),
            replaces: replacing,
        });
        if sent.is_err() {
            self.core.read(|state| {
                state.e2ee.recovery().cancel(draft);
            });
        }
        E2eeAnswer::Taken
    }

    pub(super) async fn recovery_confirm(
        &mut self,
        number: u64,
        typed: Zeroizing<String>,
        claim: &Claim,
    ) -> E2eeAnswer {
        // Seen on the list since it was last pressed.
        let on = self.core.read(|state| state.e2ee.recovery().on.clone());
        if let Some((_, id)) = on.filter(|(on, _)| *on == number) {
            let still = self.recovery_on_list().as_ref() == Some(&id) && !self.is_removing(&id);
            return if still {
                E2eeAnswer::Taken
            } else {
                E2eeAnswer::Stale
            };
        }
        let matches = self.core.read(|state| {
            let mut drafts = state.e2ee.recovery();
            let draft = drafts.get(number)?;
            Some(last_groups_match(&draft.key.shown(), &typed))
        });
        drop(typed);
        match matches {
            None => return E2eeAnswer::Stale,
            Some(false) => return E2eeAnswer::Mismatch,
            Some(true) => {}
        }
        let read = self.keys_usable() && self.read_me(TAP_CALL).await.is_ok();
        // A post with no answer may be stored.
        let mut unknown = self
            .core
            .read(|state| state.e2ee.recovery().sent() == Some(number));
        if !read {
            return not_done(unknown);
        }
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        let mut asked_wait = None;
        let (mut conflicts, mut lost) = (0, 0);
        loop {
            match self.settle_recovery(number) {
                Stands::On => return E2eeAnswer::Taken,
                Stands::Gone => return E2eeAnswer::Stale,
                Stands::Open => {}
            }
            let body = match self.recovery_body(number) {
                Ok(body) => body,
                // An earlier post may be stored: the draft stays as sent.
                Err(_) if unknown => break,
                Err(answer) => {
                    self.give_up_sending(number);
                    return answer;
                }
            };
            let user = self.who.user().to_owned();
            // The last thing before the request: a cancel before this stops it.
            if !self.core.read(|state| state.e2ee.recovery().send(number)) {
                return E2eeAnswer::Stale;
            }
            self.publish();
            let call = self
                .backend
                .e2ee_controller_add_entries(&self.key.session, user, body);
            let sent = within(TAP_CALL, call).await;
            if let Err(error) = &sent {
                asked_wait = self.keep_recovery_wait(error).or(asked_wait);
            }
            let read = self.read_me(TAP_CALL).await.is_ok();
            if read {
                match self.settle_recovery(number) {
                    Stands::On => return E2eeAnswer::Taken,
                    Stands::Gone => return E2eeAnswer::Stale,
                    Stands::Open => {}
                }
            }
            match sent {
                // Taken by the server, and not seen on the list.
                Ok(_) => {
                    unknown = true;
                    break;
                }
                Err(error) if is_conflict(&error) => {
                    conflicts += 1;
                    if !read || conflicts > 1 {
                        break;
                    }
                }
                Err(error) if maybe_taken(&error) => {
                    unknown = true;
                    lost += 1;
                    if !read || lost > 1 {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        if unknown {
            // Tried again by itself, after the list was read.
            self.need_sync = true;
            self.retries.fail_after(RetryKey::Recovery, asked_wait);
        } else {
            self.give_up_sending(number);
        }
        not_done(unknown)
    }

    /// Nothing of it can be on the server: it waits for the person to press again.
    fn give_up_sending(&self, number: u64) {
        self.core.read(|state| state.e2ee.recovery().unsend(number));
    }

    /// How long the server asked to be left alone before a key is sent again.
    fn keep_recovery_wait(&mut self, error: &E2eeCallError) -> Option<Duration> {
        let E2eeCallError::Failed { retry_after_ms, .. } = error else {
            return None;
        };
        let asked = retry_after_ms.map(Duration::from_millis)?;
        self.recovery_wait = Some(Instant::now() + asked);
        Some(asked)
    }

    fn settle_recovery(&self, number: u64) -> Stands {
        let on_list = self.recovery_on_list();
        // The key being sent, if my list names it: it arrived there.
        let arrived = self
            .core
            .read(|state| state.e2ee.recovery().get(number).map(|d| d.id.clone()))
            .is_some_and(|id| self.named(&id));
        self.core.read(|state| {
            let mut drafts = state.e2ee.recovery();
            if let Some((on, id)) = &drafts.on
                && *on == number
            {
                return if on_list.as_ref() == Some(id) {
                    Stands::On
                } else {
                    Stands::Gone
                };
            }
            let Some(draft) = drafts.get(number) else {
                return Stands::Gone;
            };
            let stands = if on_list.as_ref() == Some(&draft.id) {
                Stands::On
            } else if arrived || on_list != draft.replaces {
                Stands::Gone
            } else {
                return Stands::Open;
            };
            let on = matches!(stands, Stands::On).then(|| (number, draft.id.clone()));
            drafts.clear();
            drafts.on = on;
            stands
        })
    }

    /// After my list was read: a key that is being sent may be on it, or may not go anymore.
    pub(super) fn settle_pending_recovery(&mut self) {
        let Some(number) = self.core.read(|state| state.e2ee.recovery().sent()) else {
            return;
        };
        if matches!(self.settle_recovery(number), Stands::Open) {
            let unsent = self.core.read(|state| {
                let mut drafts = state.e2ee.recovery();
                let refused = drafts.get(number).is_some_and(|draft| draft.refused);
                if refused {
                    drafts.unsend(number);
                }
                refused
            });
            if !unsent {
                return;
            }
        }
        self.retries.done(RetryKey::Recovery);
    }

    /// The request that takes the old recovery key off and puts the draft's on, as the rules
    /// say for my list as it is. `Err` is the answer for the tap.
    fn recovery_body(&self, number: u64) -> Result<wire::AddEeListEntriesDto, E2eeAnswer> {
        let failed = E2eeAnswer::Failed;
        let list = self.own_list().ok_or(failed)?;
        let mine: SigningKey = self.signing_key().ok_or(failed)?;
        let user: UserId = user_id(self.who.user()).ok_or(failed)?;
        let (subject, consent, id) = self.core.read(|state| {
            let mut drafts = state.e2ee.recovery();
            let draft = drafts.get(number).ok_or(E2eeAnswer::Stale)?;
            let sign = draft.key.signing_key(user);
            let seal = draft.key.seal_secret(user).public();
            let consent = sign.consent(user, list.identity(), Role::Recovery, &seal);
            let subject = Subject {
                sign: sign.public(),
                seal,
                role: Role::Recovery,
            };
            Ok((subject, consent, draft.id.clone()))
        })?;
        // `old` is the one the person was told of: `settle_recovery` saw to that.
        let mut held = self.device.clone().ok_or(failed)?;
        let asked = held.apply(Event::TapMakeRecovery {
            device: id,
            native: true,
        });
        let Answer::AddRecovery { old, .. } = asked else {
            return Err(failed);
        };
        let mut next = list.clone();
        if let Some(old) = old {
            let old: DeviceId = super::history::device_id(&old).ok_or(failed)?;
            let subject = next
                .active()
                .iter()
                .find(|subject| semaphore_e2ee::device_id(&subject.sign) == old)
                .copied()
                .ok_or(failed)?;
            next.append_remove(&mine, subject, &[])
                .map_err(|_| failed)?;
        }
        next.append_add(&mine, subject, consent, &[])
            .map_err(|_| failed)?;
        entries_from(&next, list.number() + 1).ok_or(failed)
    }

    /// Sends a key again whose post has no known outcome; the list was read since.
    pub(super) fn post_recovery(&mut self) {
        let waiting = self
            .recovery_wait
            .is_some_and(|until| until > Instant::now());
        if waiting || !self.keys_usable() || !self.retries.due(RetryKey::Recovery) {
            return;
        }
        let Some(number) = self.core.read(|state| state.e2ee.recovery().sent()) else {
            return;
        };
        let body = match self.recovery_body(number) {
            Ok(body) => body,
            Err(_) => {
                self.retries.fail(RetryKey::Recovery);
                return;
            }
        };
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        let user = self.who.user().to_owned();
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_controller_add_entries(&session, user, body);
            Answered::Recovery(answered(call).await.map(drop))
        }));
    }

    /// What the server stored is what the list says: it is read before anything else.
    pub(super) async fn recovery_posted(&mut self, result: Result<(), E2eeCallError>) {
        self.need_sync = true;
        let asked = result
            .as_ref()
            .err()
            .and_then(|error| self.keep_recovery_wait(error));
        match result.as_ref().err().map(refusal) {
            Some(Refusal::Off) => self.off = true,
            Some(Refusal::NotOnDevice) => {
                self.forget_registration().await;
                self.retries.fail(RetryKey::Recovery);
            }
            // Refused for good: it waits for something new.
            Some(Refusal::Failed(code)) if code != "CONFLICT" => {
                log::warn!("e2ee: a recovery key was refused ({code})");
                self.core.read(|state| {
                    let mut drafts = state.e2ee.recovery();
                    if let Some(number) = drafts.sent()
                        && let Some(draft) = drafts.get(number)
                    {
                        draft.refused = true;
                    }
                });
                self.retries.hold(RetryKey::Recovery);
            }
            _ => self.retries.fail_after(RetryKey::Recovery, asked),
        }
    }

    pub(super) async fn recovery_later(&mut self, claim: &Claim) -> E2eeAnswer {
        let Some(mut next) = self.device.clone() else {
            return E2eeAnswer::Failed;
        };
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        next.set_recovery_later();
        if self.commit(account::save(next)).await {
            E2eeAnswer::Taken
        } else {
            E2eeAnswer::Failed
        }
    }

    /// The rules' removal: stored first, and sent by its task.
    pub(super) async fn recovery_remove(&mut self, id: String, claim: &Claim) -> E2eeAnswer {
        if !self.keys_usable() {
            return E2eeAnswer::Failed;
        }
        // Where the server can be reached, the key named is checked against the list of now.
        let _ = self.read_me(TAP_CALL).await;
        // The key stays the list's while its messages are arriving.
        if self.arriving() {
            return E2eeAnswer::Underway;
        }
        if self.recovery_on_list().as_ref() != Some(&id) {
            return E2eeAnswer::Stale;
        }
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        let remove = Event::TapRemove { device: id.clone() };
        match self.answer_to(remove).await {
            Some(Answer::None) if self.is_removing(&id) => E2eeAnswer::Taken,
            _ => E2eeAnswer::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_text_says_nothing_of_the_draft() {
        let key = RecoveryKey::new(&mut |out: &mut [u8]| out.fill(7));
        let drafts = Drafts {
            draft: Some(Box::new(Draft {
                number: 1,
                key,
                replaces: Some("old".into()),
                id: "new".into(),
                sent: true,
                refused: false,
            })),
            ..Drafts::default()
        };
        assert_eq!(format!("{drafts:?}"), "Recovery(..)");
    }
}
