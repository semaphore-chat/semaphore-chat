//! What a person tapped. A tap reads the server first where its answer depends on it, applies to
//! the newest stored state, and is claimed before the first thing that can't be undone.
//!
//! Every wait in here has a limit; a session that ends drops the whole run, tap and all.

use std::time::Duration;

use semaphore_e2ee::rules::{Action, Answer, Ask, Event, Status};
use semaphore_e2ee::{List, Role, SignKey, base64url, device_id};
use semaphore_wire::types as wire;
use tokio::time::{Instant, timeout};
use zeroize::Zeroizing;

use super::devices::{removal, row_of, sessions_of};
use super::{Run, finished, user_id};
use crate::backend::E2eeCallError;
use crate::e2ee::account;
use crate::e2ee::tap::{Claim, Tap, Tapped};
use crate::lifecycle::ConnectionState;
use crate::model::{E2eeAnswer, E2eeSignOut};

/// The longest one of a tap's reads may take.
const TAP_CALL: Duration = Duration::from_secs(4);
/// The longest signing out waits for the server, all calls together.
const SIGN_OUT_SERVER: Duration = Duration::from_secs(5);
/// The longest one call of signing out may take.
const SIGN_OUT_CALL: Duration = Duration::from_secs(3);
/// The longest the secret store may take for a tap's write.
const TAP_KEYS: Duration = Duration::from_secs(8);
/// The longest the call that starts a list over may take.
const START_CALL: Duration = Duration::from_secs(8);

async fn within<T>(
    limit: Duration,
    call: impl Future<Output = Result<T, E2eeCallError>>,
) -> Result<T, E2eeCallError> {
    timeout(limit, call)
        .await
        .unwrap_or(Err(E2eeCallError::Failed {
            status: None,
            code: None,
        }))
}

fn is_conflict(error: &E2eeCallError) -> bool {
    matches!(error, E2eeCallError::Failed { code, .. } if code.as_deref() == Some("CONFLICT"))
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
                shown,
                older,
            } => self.yes(device, &shown, older, &claim).await,
            Tap::No { device } => self.no(device, &claim).await,
            Tap::SignOut(choice) => self.sign_out(choice, &claim).await,
            Tap::StartOver { password } => self.start_over(password, &claim).await,
        };
        // The screens have what the tap did before it is answered.
        self.publish();
        let _ = answer.send(result);
    }

    fn status(&self) -> Option<Status> {
        self.device.as_ref().map(|device| device.state.own().status)
    }

    fn suspended(&self) -> bool {
        self.core
            .read(|state| state.connection == ConnectionState::Suspended)
    }

    /// Gives up the call under way, which counts as one whose answer was lost.
    fn interrupt(&mut self) {
        if self.server.take().is_some() {
            self.need_sync = true;
        }
    }

    /// Reads my devices and lists now, and stores what they say.
    async fn read_me(&mut self, limit: Duration) -> bool {
        if self.suspended() || self.device.is_none() {
            return false;
        }
        self.interrupt();
        let call = self.backend.e2ee_controller_get_me(&self.key.session);
        let Ok(me) = within(limit, call).await else {
            self.need_sync = true;
            return false;
        };
        self.need_sync = false;
        self.synced(me).await
    }

    async fn yes(&mut self, device: String, seen: &str, older: bool, claim: &Claim) -> E2eeAnswer {
        if !self.keys_usable() || !self.read_me(TAP_CALL).await {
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
            _ => E2eeAnswer::Failed,
        }
    }

    async fn no(&mut self, device: String, claim: &Claim) -> E2eeAnswer {
        if self.device.is_none() || !claim.claim() {
            return E2eeAnswer::Failed;
        }
        if self.change(Event::TapNo { device }).await {
            E2eeAnswer::Taken
        } else {
            E2eeAnswer::Failed
        }
    }

    // Signing out

    /// Older messages that a device was promised and has not been sent.
    fn history_to_send(&self) -> bool {
        self.device.as_ref().is_some_and(|device| {
            device.state.own().adding.values().any(|older| *older)
                || device
                    .state
                    .todo()
                    .iter()
                    .any(|task| matches!(task.action, Action::SealHistory { .. }))
        })
    }

    async fn sign_out(&mut self, choice: E2eeSignOut, claim: &Claim) -> E2eeAnswer {
        match choice {
            E2eeSignOut::Keep => E2eeAnswer::Taken,
            E2eeSignOut::Ask => self.sign_out_asking(claim).await,
            E2eeSignOut::Delete => self.sign_out_deleting(claim).await,
        }
    }

    /// Decides on a list read now; a conflict means reading again and deciding again, once.
    async fn sign_out_asking(&mut self, claim: &Claim) -> E2eeAnswer {
        let deadline = Instant::now() + SIGN_OUT_SERVER;
        let left = || SIGN_OUT_CALL.min(deadline.saturating_duration_since(Instant::now()));
        for _ in 0..2 {
            if self.status() == Some(Status::Removed) {
                break;
            }
            if !self.read_me(left()).await {
                return E2eeAnswer::KeptKeys;
            }
            let Some(status) = self.status() else {
                return E2eeAnswer::KeptKeys;
            };
            if status == Status::Removed {
                break;
            }
            if self.history_to_send() {
                return E2eeAnswer::SendingHistory;
            }
            // Its keys may be the only ones left for the older messages.
            if status == Status::Stopped {
                return E2eeAnswer::LastDevice;
            }
            if !self.keys_usable() || self.secret.is_some() {
                return E2eeAnswer::KeptKeys;
            }
            if status != Status::Listed {
                if self
                    .device
                    .as_ref()
                    .is_none_or(|d| !d.old_keys().is_empty())
                {
                    return E2eeAnswer::LastDevice;
                }
                return self.leave(claim).await;
            }
            let (Some(list), Some(keys)) = (
                self.own_list(),
                self.device.as_ref().and_then(|device| device.keys()),
            ) else {
                return E2eeAnswer::KeptKeys;
            };
            let key = keys.signing_key();
            if !self.another_device_stays(list, &key.public()) {
                return E2eeAnswer::LastDevice;
            }
            let Some(body) = removal(list, &key) else {
                return E2eeAnswer::KeptKeys;
            };
            if !claim.claim() {
                return E2eeAnswer::Failed;
            }
            let user = self.who.user().to_owned();
            let call = self
                .backend
                .e2ee_controller_add_entries(&self.key.session, user, body);
            match within(left(), call).await {
                Ok(_) => return self.leave(claim).await,
                // Read again and decide again. After a lost answer the list shows what was done.
                Err(error) => {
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

    /// Whether another app device is on `list` and is not being removed.
    fn another_device_stays(&self, list: &List, own: &SignKey) -> bool {
        let Some(device) = &self.device else {
            return false;
        };
        let removing = &device.state.own().removing;
        list.active().iter().any(|subject| {
            let id = uuid::Uuid::from_bytes(*device_id(&subject.sign).as_bytes()).to_string();
            subject.role == Role::App
                && subject.sign != *own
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
        let mut body = None;
        if self.status() == Some(Status::Listed) && self.read_me(SIGN_OUT_CALL).await {
            body = self
                .own_list()
                .zip(self.device.as_ref().and_then(|device| device.keys()))
                .and_then(|(list, keys)| removal(list, &keys.signing_key()));
        }
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        self.interrupt();
        if self.status() != Some(Status::Removed) && !self.change(Event::TapSignOutDelete).await {
            return E2eeAnswer::Failed;
        }
        // From here on it is stored as chosen, and is finished also if a step fails now.
        if !self.drop_removal().await || !self.delete_keys_now().await {
            return E2eeAnswer::Underway;
        }
        if let Some(body) = body {
            let user = self.who.user().to_owned();
            let call = self
                .backend
                .e2ee_controller_add_entries(&self.key.session, user, body);
            if within(SIGN_OUT_CALL, call).await.is_err() {
                log::warn!("e2ee: the server was not told of a sign-out");
            }
        }
        self.end_leaving().await;
        E2eeAnswer::Taken
    }

    /// Marks the rules' own removal task done: the tap sends it.
    async fn drop_removal(&mut self) -> bool {
        match self.task_where(|a| *a == Action::RemoveSelf) {
            Some(task) => self.change(Event::Did { id: task.id }).await,
            None => true,
        }
    }

    /// This device is off the list, or never was on it: its keys and state go.
    async fn leave(&mut self, claim: &Claim) -> E2eeAnswer {
        if !claim.claim() {
            return E2eeAnswer::Failed;
        }
        if self.status() != Some(Status::Removed) && !self.change(Event::TapSignOutDelete).await {
            return E2eeAnswer::Failed;
        }
        self.finish_leaving().await
    }

    async fn finish_leaving(&mut self) -> E2eeAnswer {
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
        if self.device.is_none() || !self.keys_usable() || !self.read_me(TAP_CALL).await {
            return E2eeAnswer::Failed;
        }
        // Another device let this one in meanwhile.
        if matches!(self.status(), Some(Status::Listed | Status::Removed)) {
            return E2eeAnswer::Stale;
        }
        let Some(password) = password else {
            return E2eeAnswer::NeedsProof { warn: self.sealed };
        };
        self.starting_over = true;
        let sent = self.start_list_over(password, claim).await;
        self.starting_over = false;
        // Reading the list says whether the server took it, and ends the start if it did not.
        let read = self.read_me(TAP_CALL).await;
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
        self.make_keys(keep_old);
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
            }) if !matches!(code.as_deref(), Some("E2EE_OFF" | "PASSWORD_SIGN_IN_OFF")) => {
                Err(E2eeAnswer::WrongPassword)
            }
            Err(_) => Err(failed),
        }
    }
}
