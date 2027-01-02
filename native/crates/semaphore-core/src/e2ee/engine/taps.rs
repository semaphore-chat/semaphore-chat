//! What a person tapped. A tap reads the server first where its answer depends on it, applies to
//! the newest stored state, and is claimed before the first thing that can't be undone.
//!
//! Every wait in here has a limit; a session that ends drops the whole run, tap and all.

use std::time::Duration;

use semaphore_e2ee::rules::{Action, Answer, Ask, Event, Status, Tell};
use semaphore_e2ee::{List, Role, SignKey, SigningKey, base64url, device_id};
use semaphore_wire::types as wire;
use tokio::time::{Instant, timeout};
use zeroize::Zeroizing;

use super::devices::{removal, row_of, sessions_of};
use super::{RetryKey, Run, device_todo, finished, newest_own, read_lists, user_id};
use crate::backend::E2eeCallError;
use crate::e2ee::tap::{Claim, Tap, Tapped};
use crate::e2ee::{account, words};
use crate::lifecycle::ConnectionState;
use crate::model::{E2eeAnswer, E2eeBusy, E2eeSignOut};

/// The longest one of a tap's reads may take.
pub(super) const TAP_CALL: Duration = Duration::from_secs(4);
/// The longest signing out waits for the server, all calls together.
const SIGN_OUT_SERVER: Duration = Duration::from_secs(5);
/// The longest one call of signing out may take.
const SIGN_OUT_CALL: Duration = Duration::from_secs(3);
/// The longest the secret store may take for a tap's write.
pub(super) const TAP_KEYS: Duration = Duration::from_secs(8);
/// The longest the call that starts a list over may take.
const START_CALL: Duration = Duration::from_secs(8);

pub(super) async fn within<T>(
    limit: Duration,
    call: impl Future<Output = Result<T, E2eeCallError>>,
) -> Result<T, E2eeCallError> {
    timeout(limit, call)
        .await
        .unwrap_or(Err(E2eeCallError::Failed {
            status: None,
            code: None,
            retry_after_ms: None,
        }))
}

pub(super) fn is_conflict(error: &E2eeCallError) -> bool {
    matches!(error, E2eeCallError::Failed { code, .. } if code.as_deref() == Some("CONFLICT"))
}

/// The session ended before the answer could be read.
pub(super) fn session_over(error: &E2eeCallError) -> bool {
    matches!(
        error,
        E2eeCallError::SessionChanged
            | E2eeCallError::NotSent
            | E2eeCallError::Failed {
                status: Some(401),
                ..
            }
    )
}

/// No answer, or one that does not say whether the request was carried out.
pub(super) fn maybe_taken(error: &E2eeCallError) -> bool {
    matches!(
        error,
        E2eeCallError::Failed {
            status: None | Some(500..),
            ..
        }
    )
}

impl Run<'_> {
    pub(super) async fn tapped(&mut self, tapped: Tapped) {
        let Tapped { tap, claim, answer } = tapped;
        if claim.given_up() {
            return;
        }
        let result = match tap {
            Tap::Yes {
                device,
                revision,
                older,
            } => {
                let shown = self
                    .core
                    .read(|state| state.e2ee.questions().shown(&device, revision));
                match shown {
                    Some(shown) => {
                        self.answering(&device, E2eeBusy::Yes);
                        let session = self.session_of(&device);
                        let result = self.yes(device.clone(), &shown, older, &claim).await;
                        self.answered(&device, E2eeBusy::Yes, result, session);
                        result
                    }
                    None => E2eeAnswer::Stale,
                }
            }
            Tap::No { device } => {
                self.answering(&device, E2eeBusy::No);
                let session = self.session_of(&device);
                let (result, denial) = self.no(device.clone(), &claim).await;
                self.denied(&device, result, session, denial);
                result
            }
            Tap::SendOlder { device } => self.send_older_to(device, &claim).await,
            Tap::Ask { device } => self.ask(&device),
            Tap::CloseQuestion { device, revision } => {
                let closed = self
                    .core
                    .read(|state| state.e2ee.questions().close(&device, revision));
                if closed {
                    E2eeAnswer::Taken
                } else {
                    E2eeAnswer::Stale
                }
            }
            Tap::Dismiss { key } => self.dismiss(&key, &claim).await,
            Tap::SignOut(choice) => {
                let result = self.sign_out(choice, &claim).await;
                if matches!(result, E2eeAnswer::Taken | E2eeAnswer::KeptKeys) {
                    self.core.read(|state| state.e2ee.recovery().clear());
                    self.drop_recovery();
                }
                result
            }
            Tap::RecoveryMake { shown } => self.recovery_make(shown, &claim).await,
            Tap::RecoveryConfirm { draft, typed } => {
                self.recovery_confirm(draft, typed, &claim).await
            }
            Tap::Recover { key, remove } => self.recover(key, remove, &claim).await,
            Tap::RecoveryLater => self.recovery_later(&claim).await,
            Tap::RecoveryRemove { id } => self.recovery_remove(id, &claim).await,
            Tap::OlderSeen => self.older_seen(&claim).await,
            Tap::ThatWasMe => self.that_was_me(&claim).await,
            Tap::Turn { chat, on } => self.turn_tap(chat, on, &claim).await,
            Tap::CancelTurn { chat } => self.cancel_turn_tap(chat, &claim).await,
            Tap::WriteReadable { chat, record } => {
                self.write_readable_tap(chat, record, &claim).await
            }
            Tap::UseServerDevices { doubt } => self.use_server_devices(doubt, &claim).await,
            Tap::SetUpAgain => self.set_up_again(&claim).await,
            Tap::StartOver { password } => self.start_over(password, &claim).await,
        };
        // The screens have what the tap did before it is answered.
        self.publish();
        let _ = answer.send(result);
        self.hold_for_removal();
    }

    /// The session a device is in, as far as known.
    fn session_of(&self, device: &str) -> Option<String> {
        row_of(&self.waiting, device)
            .and_then(|waiting| waiting.row.session_id.clone())
            .or_else(|| self.sessions.get(device).cloned().flatten())
    }

    fn answering(&mut self, device: &str, what: E2eeBusy) {
        self.core
            .read(|state| state.e2ee.questions().answering(device, what));
        self.publish();
    }

    fn answered(&self, device: &str, what: E2eeBusy, answer: E2eeAnswer, session: Option<String>) {
        let now = Instant::now();
        self.core.read(|state| {
            let mut questions = state.e2ee.questions();
            questions.answered(device, what, answer, session, now);
        });
    }

    /// What a no did, and what is said once the session is ended.
    fn denied(
        &self,
        device: &str,
        answer: E2eeAnswer,
        session: Option<String>,
        denial: &'static str,
    ) {
        let now = Instant::now();
        self.core.read(|state| {
            let mut questions = state.e2ee.questions();
            questions.denied(device, answer, session, denial, now);
        });
    }

    fn ask(&self, device: &str) -> E2eeAnswer {
        if row_of(&self.waiting, device).is_none() {
            return E2eeAnswer::Stale;
        }
        self.core.read(|state| state.e2ee.questions().ask(device));
        E2eeAnswer::Taken
    }

    async fn dismiss(&mut self, key: &str, claim: &Claim) -> E2eeAnswer {
        let Some(own) = self.device.as_ref().map(|d| d.state.own().device.clone()) else {
            return E2eeAnswer::Failed;
        };
        // A key of another device, so of another account or of keys since replaced.
        let Some(what) = key
            .strip_prefix(&own)
            .and_then(|rest| rest.strip_prefix(':'))
        else {
            return E2eeAnswer::Stale;
        };
        if let Some(device) = what.strip_prefix("ready:") {
            let found = self
                .core
                .read(|state| state.e2ee.questions().dismiss_ready(device));
            if !found {
                return E2eeAnswer::Stale;
            }
            // Its "can read now" was never shown: "is ready" said it.
            let covered: Vec<u64> = device_todo(&self.device)
                .iter()
                .filter(|task| {
                    matches!(&task.action, Action::Tell { what: Tell::DeviceAdded { device: of, .. } } if of == device)
                })
                .map(|task| task.id)
                .collect();
            for id in covered {
                self.change(Event::Did { id }).await;
            }
            return E2eeAnswer::Taken;
        }
        let told = what.parse::<u64>().ok().filter(|id| {
            device_todo(&self.device)
                .iter()
                .any(|t| t.id == *id && matches!(t.action, Action::Tell { .. }))
        });
        let Some(task) = told else {
            return E2eeAnswer::Stale;
        };
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        if self.change(Event::Did { id: task }).await {
            E2eeAnswer::Taken
        } else {
            E2eeAnswer::Failed
        }
    }

    pub(super) fn status(&self) -> Option<Status> {
        self.device.as_ref().map(|device| device.state.own().status)
    }

    pub(super) fn suspended(&self) -> bool {
        self.core
            .read(|state| state.connection == ConnectionState::Suspended)
    }

    /// Gives up the call under way, which counts as one whose answer was lost.
    fn interrupt(&mut self) {
        if self.drop_call() {
            self.need_sync = true;
        }
    }

    /// Reads my devices and lists now, and stores what they say. `Err` says whether that was
    /// because the session is over.
    pub(super) async fn read_me(&mut self, limit: Duration) -> Result<(), bool> {
        if self.suspended() || self.device.is_none() {
            return Err(false);
        }
        self.interrupt();
        let call = self.backend.e2ee_controller_get_me(&self.key.session);
        let me = match within(limit, call).await {
            Ok(me) => me,
            Err(error) => {
                self.need_sync = true;
                return Err(session_over(&error));
            }
        };
        self.need_sync = false;
        if self.synced(me).await {
            Ok(())
        } else {
            Err(false)
        }
    }

    async fn yes(&mut self, device: String, seen: &str, older: bool, claim: &Claim) -> E2eeAnswer {
        if !self.keys_usable() || self.read_me(TAP_CALL).await.is_err() {
            return E2eeAnswer::Failed;
        }
        let call = self.backend.e2ee_sessions(&self.key.session);
        let Ok(sessions) = within(TAP_CALL, call).await else {
            return E2eeAnswer::Failed;
        };
        self.live = Some(sessions_of(sessions));
        self.need_sessions = false;
        let Some(state) = self.device.as_ref().map(|device| &device.state) else {
            return E2eeAnswer::Failed;
        };
        let signed_in = |id: &Option<String>| {
            id.as_ref()
                .is_some_and(|id| self.live.as_ref().is_some_and(|live| live.contains_key(id)))
        };
        let Some(waiting) = row_of(&self.waiting, &device)
            .filter(|waiting| waiting.consent == seen && signed_in(&waiting.row.session_id))
        else {
            return E2eeAnswer::Stale;
        };
        match state.ask_about(&device, &waiting.fact) {
            Ask::No => return E2eeAnswer::Stale,
            Ask::Doubt => return E2eeAnswer::Doubt,
            Ask::Ask | Ask::Full => {}
        }
        let event = Event::TapYes {
            device: device.clone(),
            consent_for: waiting.fact.clone(),
            history: older,
        };
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        self.shown.insert(device, seen.to_owned());
        match self.answer_to(event).await {
            Some(Answer::None) => E2eeAnswer::Taken,
            Some(Answer::PickDeviceToRemove) => E2eeAnswer::Full,
            Some(Answer::Doubt) => E2eeAnswer::Doubt,
            // The screen is to stop: what it shows is not what is held.
            Some(Answer::Stale | Answer::OtherPerson) => E2eeAnswer::Stale,
            _ => E2eeAnswer::Failed,
        }
    }

    /// The rules take the tap only while this device speaks for the list and the target is on
    /// it. Pressed again, what had given up is tried once more.
    async fn send_older_to(&mut self, device: String, claim: &Claim) -> E2eeAnswer {
        if !self.keys_usable() {
            return E2eeAnswer::Failed;
        }
        let own = self.device.as_ref().map(|held| &held.state.own().device);
        if own == Some(&device) || self.hand_over(&device).is_none() {
            return E2eeAnswer::Stale;
        }
        let event = Event::TapSendHistory {
            device: device.clone(),
        };
        if !claim.claim() || !self.change(event).await {
            return E2eeAnswer::Failed;
        }
        // What was asked for does not wait for a repair's request.
        if self.history.repairing() {
            self.interrupt();
        }
        let task = self.task_where(
            |action| matches!(action, Action::SealHistory { device: to } if *to == device),
        );
        match task {
            Some(task) => {
                self.retries.done(RetryKey::Task(task.id));
                E2eeAnswer::Taken
            }
            None => E2eeAnswer::Stale,
        }
    }

    /// The no is stored first: from then on the rules take the device off the list whenever a
    /// list of mine names it. The list is read after that, and says what there is to tell: taken
    /// off it now, still on it, or never named on it. Gives the answer and the sentence for the
    /// question.
    async fn no(&mut self, device: String, claim: &Claim) -> (E2eeAnswer, &'static str) {
        let plain = words::DENIED_PLAIN;
        let Some(own) = self.device.as_ref().map(|d| d.state.own().device.clone()) else {
            return (E2eeAnswer::Failed, plain);
        };
        if device == own {
            return (E2eeAnswer::Stale, plain);
        }
        if self.moving_from(&device) {
            return (E2eeAnswer::StillMoving, self.moving_words());
        }
        // An approval of a code for this device ends with the no.
        if let Some(waiting) = row_of(&self.waiting, &device) {
            let (who, now) = (&self.who, self.core.now_ms());
            self.core
                .read(|state| state.e2ee.take_expected_for(who, &waiting.row, now));
        }
        // An entry for it may be on its way.
        let adding = self
            .device
            .as_ref()
            .is_some_and(|held| held.state.own().adding.contains_key(&device));
        let event = Event::TapNo {
            device: device.clone(),
        };
        if !claim.claim() || !self.change(event).await {
            return (E2eeAnswer::Failed, plain);
        }
        let read = self.read_me(TAP_CALL).await.is_ok();
        if adding && read && !self.named(&device) {
            // Read again in a moment: what was sent may land after this reading.
            self.need_sync = true;
            self.retries.fail(RetryKey::Sync);
        }
        if !self.on_list(&device) {
            let unlisted = read && !adding && !self.named(&device);
            let said = if unlisted { words::DENIED_BODY } else { plain };
            return (E2eeAnswer::Taken, said);
        }
        let listed = (E2eeAnswer::SessionOnly, words::DENIED_LISTED);
        let remove = Event::TapRemove {
            device: device.clone(),
        };
        match self.answer_to(remove).await {
            Some(Answer::SessionOnly) => listed,
            Some(Answer::None) if self.is_removing(&device) => (E2eeAnswer::Taken, plain),
            // No room for another removal: the rules try again after each event.
            Some(Answer::None) => listed,
            _ => (E2eeAnswer::Failed, plain),
        }
    }

    /// Whether my newest list has an entry for the device.
    pub(super) fn named(&self, device: &str) -> bool {
        self.device
            .as_ref()
            .and_then(|held| newest_own(&held.state))
            .is_some_and(|list| list.entries.iter().any(|entry| entry.device == device))
    }

    /// A device that got a no, or is being taken off the list: it is sent nothing.
    pub(super) fn unwanted(&self, device: &str) -> bool {
        self.is_removing(device)
            || self
                .device
                .as_ref()
                .is_some_and(|held| held.state.own().refused.iter().any(|id| id == device))
    }

    pub(super) fn is_removing(&self, device: &str) -> bool {
        self.device.as_ref().is_some_and(|held| {
            let removing = &held.state.own().removing;
            removing.iter().any(|removing| removing.device == device)
        })
    }

    pub(super) fn on_list(&self, device: &str) -> bool {
        self.device
            .as_ref()
            .and_then(|held| newest_own(&held.state))
            .and_then(|list| list.entries.iter().rev().find(|e| e.device == device))
            .is_some_and(|entry| entry.kind != semaphore_e2ee::Kind::Remove)
    }

    // Signing out

    /// Older messages that a device was promised and has not been sent.
    fn history_to_send(&self) -> bool {
        // Only this device's earlier keys open what is still to be moved.
        let moving =
            self.device.as_ref().is_some_and(|d| d.reseal_old()) && self.old_entry_on_list();
        moving
            || self.device.as_ref().is_some_and(|device| {
                device.state.own().adding.values().any(|older| *older)
                    || device
                        .state
                        .todo()
                        .iter()
                        .any(|task| matches!(task.action, Action::SealHistory { .. }))
            })
    }

    async fn sign_out(&mut self, choice: E2eeSignOut, claim: &Claim) -> E2eeAnswer {
        // Done already: what is left is ending the session.
        if self.ended.as_ref() == Some(&self.key.session.session) {
            return E2eeAnswer::Taken;
        }
        match choice {
            E2eeSignOut::Keep => E2eeAnswer::Taken,
            E2eeSignOut::Ask => self.sign_out_asking(claim).await,
            E2eeSignOut::Delete => self.sign_out_deleting(claim).await,
        }
    }

    /// Decides on a list and sessions read now; a conflict means reading again and deciding
    /// again, once. The keys go only when the server has taken this device off its list, or
    /// may have: another device that is signed in stays on it then.
    async fn sign_out_asking(&mut self, claim: &Claim) -> E2eeAnswer {
        let deadline = Instant::now() + SIGN_OUT_SERVER;
        let left = || SIGN_OUT_CALL.min(deadline.saturating_duration_since(Instant::now()));
        // A removal was sent and its answer did not come.
        let mut unanswered = false;
        for _ in 0..2 {
            if self.status() == Some(Status::Removed) {
                break;
            }
            match self.read_me(left()).await {
                Ok(()) => {}
                // The server ends the session of a device it takes off the list.
                Err(true) if unanswered => return self.leave(claim, true).await,
                Err(_) => return E2eeAnswer::KeptKeys,
            }
            let Some(status) = self.status() else {
                return E2eeAnswer::KeptKeys;
            };
            if status == Status::Removed {
                break;
            }
            // A stopped device asks first.
            if status == Status::Stopped {
                return E2eeAnswer::LastDevice;
            }
            if !self.keys_usable() || self.secret.is_some() {
                return E2eeAnswer::KeptKeys;
            }
            if status != Status::Listed {
                // A list that can't be read may be one that let this device in.
                if self.bad_list {
                    return E2eeAnswer::KeptKeys;
                }
                if self
                    .device
                    .as_ref()
                    .is_none_or(|d| !d.old_keys().is_empty())
                {
                    return E2eeAnswer::LastDevice;
                }
                return self.leave(claim, false).await;
            }
            let (Some(list), Some(key)) = (self.own_list().cloned(), self.signing_key()) else {
                return E2eeAnswer::KeptKeys;
            };
            // Only the sessions say which of the other devices is still in use.
            let call = self.backend.e2ee_sessions(&self.key.session);
            let Ok(sessions) = within(left(), call).await else {
                return E2eeAnswer::KeptKeys;
            };
            self.live = Some(sessions_of(sessions));
            if !self.another_device_stays(&list, &key.public()) {
                return E2eeAnswer::LastDevice;
            }
            if self.history_to_send() {
                return E2eeAnswer::SendingHistory;
            }
            // A device let in here waits for a note that only this one can write, after its own.
            if self
                .device
                .as_ref()
                .is_some_and(|held| held.state.note_owed())
            {
                return E2eeAnswer::KeptKeys;
            }
            let Some(body) = removal(&list, &key) else {
                return E2eeAnswer::KeptKeys;
            };
            if !claim.claim() {
                return E2eeAnswer::Failed;
            }
            // Only this device can write the notes it owes.
            if !self.write_owed_notes(left).await {
                return E2eeAnswer::KeptKeys;
            }
            self.core.read(|state| state.e2ee.set_leaving(true));
            let user = self.who.user().to_owned();
            let call = self
                .backend
                .e2ee_controller_add_entries(&self.key.session, user, body);
            match within(left(), call).await {
                Ok(_) => return self.leave(claim, true).await,
                Err(error)
                    if session_over(&error) && (unanswered || error != E2eeCallError::NotSent) =>
                {
                    return self.leave(claim, true).await;
                }
                // Read again and decide again. After a lost answer the list shows what was done.
                Err(error) => {
                    unanswered |= maybe_taken(&error);
                    if !is_conflict(&error) && left().is_zero() {
                        break;
                    }
                }
            }
        }
        if self.status() == Some(Status::Removed) {
            self.finish_leaving().await
        } else {
            E2eeAnswer::KeptKeys
        }
    }

    pub(super) fn signing_key(&self) -> Option<SigningKey> {
        Some(self.device.as_ref()?.keys()?.signing_key())
    }

    /// Writes each note that is still owed. False if one could not be written.
    async fn write_owed_notes(&mut self, left: impl Fn() -> Duration) -> bool {
        let owed: Vec<(u64, String)> = self
            .device
            .iter()
            .flat_map(|held| held.state.todo())
            .filter_map(|task| match &task.action {
                Action::WriteNote { device } => Some((task.id, device.clone())),
                _ => None,
            })
            .collect();
        for (task, device) in owed {
            let Some(body) = self.note_body(&device) else {
                return false;
            };
            let call =
                self.backend
                    .e2ee_keys_controller_put_handover(&self.key.session, device, body);
            match within(left(), call).await {
                Ok(_) => {}
                // Stored by an earlier try.
                Err(error) if is_conflict(&error) => {}
                Err(_) => return false,
            }
            self.done(task).await;
        }
        true
    }

    /// Whether another app device is on `list`, is not being removed and is signed in.
    fn another_device_stays(&self, list: &List, own: &SignKey) -> bool {
        let Some(device) = &self.device else {
            return false;
        };
        let removing = &device.state.own().removing;
        list.active().iter().any(|subject| {
            let id = uuid::Uuid::from_bytes(*device_id(&subject.sign).as_bytes()).to_string();
            let signed_in =
                self.sessions
                    .get(&id)
                    .and_then(Option::as_ref)
                    .is_some_and(|session| {
                        *session != self.key.session.session
                            && self
                                .live
                                .as_ref()
                                .is_some_and(|live| live.contains_key(session))
                    });
            subject.role == Role::App
                && subject.sign != *own
                && signed_in
                && !removing.iter().any(|removing| removing.device == id)
        })
    }

    /// The person chose to delete: the keys go before the server is told.
    async fn sign_out_deleting(&mut self, claim: &Claim) -> E2eeAnswer {
        // Keys that can't be had, or are being written, can't be deleted now.
        if self.device.is_none() || !self.keys_usable() || self.secret.is_some() {
            return E2eeAnswer::Failed;
        }
        // Signed now, while there are keys to sign it with.
        let mut removal_to_send = None;
        let read =
            self.status() == Some(Status::Listed) && self.read_me(SIGN_OUT_CALL).await.is_ok();
        if read
            && let (Some(list), Some(key)) = (self.own_list(), self.signing_key())
            && let Some(body) = removal(list, &key)
        {
            removal_to_send = Some((key, body));
        }
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        self.interrupt();
        if read {
            // As far as it goes: the choice to delete stands.
            self.write_owed_notes(|| SIGN_OUT_CALL).await;
        }
        if self.status() != Some(Status::Removed) && !self.change(Event::TapSignOutDelete).await {
            return E2eeAnswer::Failed;
        }
        // From here on it is stored as chosen, and is finished also if a step fails now.
        let deleted = self.delete_keys_now().await;
        // A write that failed may have come after the keys were gone.
        if !deleted && !self.keys_are_gone().await {
            return E2eeAnswer::Underway;
        }
        if let Some((key, body)) = removal_to_send {
            self.core.read(|state| state.e2ee.set_leaving(true));
            if !self.tell_removed(&key, body).await {
                log::warn!("e2ee: the server was not told of a sign-out");
            }
        }
        if !deleted || !self.drop_removal().await {
            return E2eeAnswer::Underway;
        }
        self.end_leaving().await;
        E2eeAnswer::Taken
    }

    async fn keys_are_gone(&mut self) -> bool {
        matches!(
            timeout(SIGN_OUT_CALL, self.store.read_secret()).await,
            Ok(Ok(None))
        )
    }

    /// Sends the removal signed while the keys were there, signed again after a conflict.
    async fn tell_removed(&mut self, key: &SigningKey, body: wire::AddEeListEntriesDto) -> bool {
        let deadline = Instant::now() + SIGN_OUT_SERVER;
        let left = || SIGN_OUT_CALL.min(deadline.saturating_duration_since(Instant::now()));
        let user = self.who.user().to_owned();
        let call = self
            .backend
            .e2ee_controller_add_entries(&self.key.session, user.clone(), body);
        match within(left(), call).await {
            Ok(_) => return true,
            Err(error) if !is_conflict(&error) => return false,
            Err(_) => {}
        }
        let call = self.backend.e2ee_controller_get_me(&self.key.session);
        let Ok(me) = within(left(), call).await else {
            return false;
        };
        let rows: Vec<(u64, &str)> = me
            .lists
            .iter()
            .map(|list| (list.generation.get(), list.entries.as_str()))
            .collect();
        let Ok(lists) = read_lists(&user, &rows).await else {
            return false;
        };
        let newest = lists.iter().max_by_key(|list| list.generation());
        // Off it already, if there is nothing to say.
        let Some(body) = newest.and_then(|list| removal(list, key)) else {
            return true;
        };
        let call = self
            .backend
            .e2ee_controller_add_entries(&self.key.session, user, body);
        within(left(), call).await.is_ok()
    }

    /// Marks the rules' own removal task done: the tap has seen to it.
    async fn drop_removal(&mut self) -> bool {
        match self.task_where(|a| *a == Action::RemoveSelf) {
            Some(task) => self.change(Event::Did { id: task.id }).await,
            None => true,
        }
    }

    /// This device is off the list, or never was on it: its keys and state go. `told`: the
    /// server has taken it off, or may have.
    async fn leave(&mut self, claim: &Claim, told: bool) -> E2eeAnswer {
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        if self.status() != Some(Status::Removed) && !self.change(Event::TapSignOutDelete).await {
            // Off the server's list, the next reading of it finishes this.
            return if told {
                E2eeAnswer::Underway
            } else {
                E2eeAnswer::Failed
            };
        }
        self.finish_leaving().await
    }

    pub(super) async fn finish_leaving(&mut self) -> E2eeAnswer {
        if !self.drop_removal().await || !self.delete_keys_now().await {
            return E2eeAnswer::Underway;
        }
        self.end_leaving().await;
        E2eeAnswer::Taken
    }

    async fn delete_keys_now(&mut self) -> bool {
        let Some(task) = self.task_where(|a| *a == Action::DeleteKeys) else {
            return true;
        };
        let Some(plan) = self
            .device
            .clone()
            .and_then(|device| account::delete_keys(device, task.id).ok())
        else {
            return false;
        };
        self.write_keys_within(plan).await
    }

    async fn write_keys_within(&mut self, plan: account::Plan) -> bool {
        if self.secret.is_some() {
            return false;
        }
        self.write_keys(plan);
        self.kept_within().await
    }

    /// Waits for the write under way. A write that takes too long is left where it is, which the
    /// order of the writes makes safe, and the account is opened again.
    async fn kept_within(&mut self) -> bool {
        match timeout(TAP_KEYS, finished(&mut self.secret)).await {
            Ok(kept) => {
                self.apply_kept(kept).await;
                self.device.is_some() && self.problem.is_none()
            }
            Err(_) => {
                self.forget();
                self.problem = None;
                false
            }
        }
    }

    /// The session ends right after, by whoever tapped: nothing more is done in it.
    async fn end_leaving(&mut self) {
        *self.ended = Some(self.key.session.session.clone());
        if let Some(task) = self.task_where(|a| matches!(a, Action::EndSession { .. })) {
            self.change(Event::Did { id: task.id }).await;
        }
        if self.task_where(|a| *a == Action::DeleteState).is_some()
            && let Some(plan) = self.device.as_ref().map(account::delete_state)
            && self.commit(plan).await
        {
            self.forget();
        }
    }

    // Starting over

    async fn start_over(
        &mut self,
        password: Option<Zeroizing<String>>,
        claim: &Claim,
    ) -> E2eeAnswer {
        if self.device.is_none() || !self.keys_usable() || self.read_me(TAP_CALL).await.is_err() {
            return E2eeAnswer::Failed;
        }
        // Another device let this one in meanwhile.
        if matches!(self.status(), Some(Status::Listed | Status::Removed)) {
            return E2eeAnswer::Stale;
        }
        let Some(password) = password else {
            // Asked before the password is: an account without one proves itself in a browser.
            let call = self.backend.auth_methods_controller_methods();
            return match timeout(TAP_CALL, call).await {
                Ok(Ok(methods)) if methods.has_password && methods.password_sign_in => {
                    E2eeAnswer::NeedsProof { warn: self.sealed }
                }
                Ok(Ok(_)) => E2eeAnswer::StartOverInBrowser,
                _ => E2eeAnswer::Failed,
            };
        };
        self.starting_over = true;
        let sent = self.start_list_over(password, claim).await;
        self.starting_over = false;
        // Reading the list says whether the server took it, and ends the start if it did not.
        let read = self.read_me(TAP_CALL).await.is_ok();
        self.need_sync |= !read;
        if self.status() == Some(Status::Listed) {
            return E2eeAnswer::Taken;
        }
        match sent {
            Err(answer) => answer,
            Ok(()) => E2eeAnswer::Failed,
        }
    }

    /// New keys, then the list they start, sent with the password.
    async fn start_list_over(
        &mut self,
        password: Zeroizing<String>,
        claim: &Claim,
    ) -> Result<(), E2eeAnswer> {
        let failed = E2eeAnswer::Failed;
        let clock = self.core.now_ms() / 1000;
        let now = self.server_now;
        let tap = Event::TapStartOver {
            proven: true,
            sealed: self.sealed,
            now,
            clock,
        };
        match self.answer_to(tap).await {
            Some(Answer::None) => {}
            Some(Answer::ClockWrong) => return Err(E2eeAnswer::ClockWrong),
            _ => return Err(failed),
        }
        if claim.given_up() || self.secret.is_some() {
            return Err(failed);
        }
        let keys = self
            .task_where(|a| matches!(a, Action::NewKeys { .. }))
            .ok_or(failed)?;
        let Action::NewKeys { keep_old } = keys.action else {
            return Err(failed);
        };
        self.make_keys(keep_old, None);
        if self.secret.is_none() || !self.kept_within().await {
            return Err(failed);
        }
        let generation = self
            .task_where(|a| matches!(a, Action::StartList { proof: true, .. }))
            .and_then(|task| match task.action {
                Action::StartList { generation, .. } => u32::try_from(generation).ok(),
                _ => None,
            })
            .ok_or(failed)?;
        let user = user_id(self.who.user()).ok_or(failed)?;
        let keys = self.device.as_ref().and_then(|d| d.keys()).ok_or(failed)?;
        let seal = keys.seal_secret().public();
        let list =
            List::start(user, generation, &keys.signing_key(), &seal, &[]).map_err(|_| failed)?;
        let body = wire::CreateEeListDto {
            entries: base64url(list.bytes()).parse().map_err(|_| failed)?,
            password: Some(password.parse().map_err(|_| E2eeAnswer::WrongPassword)?),
            oidc_flow: None,
            proof_nonce: None,
        };
        drop(password);
        if !claim.claim() {
            return Err(failed);
        }
        let call = self
            .backend
            .e2ee_controller_create_list(&self.key.session, body);
        match within(START_CALL, call).await {
            Ok(_) => Ok(()),
            Err(E2eeCallError::Failed {
                status: Some(403),
                code,
                ..
            }) if !matches!(code.as_deref(), Some("E2EE_OFF" | "PASSWORD_SIGN_IN_OFF")) => {
                Err(E2eeAnswer::WrongPassword)
            }
            Err(_) => Err(failed),
        }
    }
}
