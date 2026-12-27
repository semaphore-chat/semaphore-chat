//! Sign-in, session restore and sign-out, and token refresh.

use super::jwt_expiry_ms;
use crate::ConnectionState;
use crate::backend::{BackendError, SessionStorage, client_codes};
use crate::cache::{CacheValue, keys};
use crate::client::{Core, user_view};
use crate::compat::{server_is_too_old, server_too_old_error, server_too_old_text, too_old_name};
use crate::links::{ServerScheme, canonical_server_url, split_server_input};
use crate::model::{
    ErrorView, ProbeOutcome, RestoreOutcome, ServerInfo, SessionState, SignOutReason, ViewKey,
};
use crate::platform::CoreError;
use crate::resync::{failed, unavailable};
use semaphore_wire::types as wire;

/// The waits between tries to read the profile once a sign-in's tokens have arrived.
const PROFILE_RETRY_MS: [u64; 3] = [1_000, 2_000, 4_000];

impl Core {
    /// The profile of a sign-in whose tokens have arrived, tried a few times. Stops early when
    /// another attempt has taken over.
    pub(crate) async fn profile_of_new_sign_in(
        &self,
        services: &crate::client::Services,
        attempt: u64,
    ) -> Result<wire::UserEntity, BackendError> {
        let mut waits = PROFILE_RETRY_MS.iter();
        loop {
            let error = match services.backend.user_controller_get_profile().await {
                Ok(profile) => return Ok(profile),
                Err(error) => error,
            };
            let Some(wait) = waits
                .next()
                .filter(|_| super::device_link::transient(&error))
            else {
                return Err(error);
            };
            tokio::time::sleep(std::time::Duration::from_millis(*wait)).await;
            if self.read(|state| state.sign_in_attempt != attempt) {
                return Err(error);
            }
        }
    }

    /// The tokens arrived and the sign-in can't go on: drops the login, here and on the server.
    /// Nothing when another attempt has taken over (that did it). Call while the attempt still
    /// reads as running.
    pub(crate) fn abandon_if_current(&self, attempt: u64) {
        let _ = self.supersede_sign_in(|state| (state.sign_in_attempt == attempt).then_some(()));
    }

    /// Before another sign-in points the backend elsewhere: the established session's socket
    /// ends with it, so nothing of the next one can reach it.
    fn end_live_socket(&self, services: &crate::client::Services) {
        if self.read(|state| state.me.is_some()) {
            services.realtime.disconnect();
            self.write(|state, _| {
                state.socket_ended();
                // The next one may be another account: none of this one's alerts under it.
                state.w2_withdraw_friend_alerts();
                state.w2.friend_waiting.clear();
            });
        }
    }

    pub async fn sign_in(
        &self,
        server_url: String,
        username: String,
        password: String,
    ) -> Result<(), CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("signing in"))?
            .clone();
        let server_url = canonical_server(&server_url)?;
        // A password sign-in replaces a browser or code sign-in still waiting.
        self.cancel_browser_sign_in();
        self.cancel_code_sign_in();
        // The session says why, as for any refused sign-in.
        if self.refuse_too_old_sign_in(&server_url).is_err() {
            return Ok(());
        }
        let attempt = self
            .supersede_sign_in(|state| {
                state.sign_in_attempt += 1;
                state.sign_in_is_new = true;
                state.sign_out_reason = None;
                state.termination = None;
                state.session = SessionState::SigningIn;
                state.view_changed(ViewKey::Session);
                state.reading.server_url = Some(server_url.clone());
                state.use_server(&server_url);
                Some(state.sign_in_attempt)
            })
            .expect("a sign-in always changes state");
        self.end_live_socket(&services);
        services.backend.set_server_url(server_url.clone());
        let body = wire::LoginRequestDto { password, username };
        let mut logged_in = false;
        let signed_in = async {
            let login = services.backend.auth_controller_login(body).await?;
            logged_in = true;
            let profile = self.profile_of_new_sign_in(&services, attempt).await?;
            Ok::<_, crate::backend::BackendError>((login, profile))
        }
        .await;
        match signed_in {
            Ok((login, profile)) => {
                self.signed_in(&services, &login.access_token, profile, attempt);
            }
            // A newer attempt owns the session now: this result writes nothing.
            Err(error) => {
                if logged_in {
                    self.abandon_if_current(attempt);
                }
                let current = self.write(|state, _| {
                    if state.sign_in_attempt != attempt {
                        return false;
                    }
                    state.session = SessionState::SignInFailed {
                        error: error.view(),
                    };
                    state.view_changed(ViewKey::Session);
                    true
                });
                // Passwords were turned off since the server was asked: ask again, so the
                // screen offers what there is.
                if current
                    && error.code.as_str() == "PASSWORD_SIGN_IN_OFF"
                    && let Err(error) = self.probe_server(server_url).await
                {
                    log::info!("asking the server how to sign in: {error}");
                }
            }
        }
        Ok(())
    }

    /// A session is established: what sign-in, restore and sign in with browser share. `attempt` is
    /// the number the caller started under (`State::sign_in_attempt`); a newer one means this
    /// result is stale and nothing is written. Whether it was written.
    pub(crate) fn signed_in(
        &self,
        services: &crate::client::Services,
        access_token: &str,
        profile: wire::UserEntity,
        attempt: u64,
    ) -> bool {
        let suspended = self.write(|state, now| {
            if state.sign_in_attempt != attempt {
                return None;
            }
            state.termination = None;
            state.sign_in_is_new = false;
            let me = user_view(&profile);
            state.me = Some(me.clone());
            // Another way in ends a code still waited for; the code's own is past that.
            state.end_code_sign_in(false);
            state.session = SessionState::SignedIn { me };
            state.e2ee.wake();
            state.sign_out_reason = None;
            state.token_expires_at_ms = jwt_expiry_ms(access_token);
            state
                .cache
                .set(keys::op(keys::PROFILE), CacheValue::Profile(profile), now);
            state.view_changed(ViewKey::Session);
            state.ensure_query(keys::op(keys::COMMUNITIES));
            state.ensure_query(keys::op(keys::UNREAD));
            state.w2_signed_in();
            state.ensure_query(keys::op(keys::APPEARANCE));
            // Suspended (the app went to the background while this signed in): the socket waits
            // for `resume`, as one already open would have, and connects then.
            let suspended = state.connection == ConnectionState::Suspended;
            state.connect_on_resume = suspended;
            Some(suspended)
        });
        let Some(suspended) = suspended else {
            log::info!("a sign-in finished after it was replaced; dropped");
            return false;
        };
        if !suspended {
            services.realtime.connect();
        }
        true
    }

    /// The ticket for starting a restore now: pass it to [`Self::restore_session_with`], after
    /// any cancel or new attempt it would let the restore be dropped before it changes anything.
    pub fn restore_ticket(&self) -> u64 {
        self.read(|state| state.sign_in_attempt)
    }

    /// Resumes the session stored for `server_url` at an earlier run, with no password: the
    /// backend refreshes it, then core reads the profile and connects, as `sign_in` does. A refused
    /// session is forgotten and the session says why (`last_sign_out`). An unreachable server
    /// keeps it, signed out for now, for the caller to offer a retry.
    pub async fn restore_session(&self, server_url: String) -> Result<RestoreOutcome, CoreError> {
        let ticket = self.restore_ticket();
        self.restore_session_with(server_url, ticket).await
    }

    /// [`Self::restore_session`], allowed to start only while the attempt number is still
    /// `ticket` ([`Self::restore_ticket`]). A cancel or new attempt since then leaves
    /// `RestoreOutcome::NoSession` without changing anything or pointing the backend anywhere.
    pub async fn restore_session_with(
        &self,
        server_url: String,
        ticket: u64,
    ) -> Result<RestoreOutcome, CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("restoring a session"))?
            .clone();
        let server_url = canonical_server(&server_url)?;
        let Some(attempt) = self.supersede_sign_in(|state| {
            if state.sign_in_attempt != ticket {
                return None;
            }
            state.sign_out_reason = None;
            state.reading.server_url = Some(server_url.clone());
            state.use_server(&server_url);
            Some(state.take_over_sign_in())
        }) else {
            return Ok(RestoreOutcome::NoSession);
        };
        self.end_live_socket(&services);
        services.backend.set_server_url(server_url.clone());
        if !services.backend.has_stored_session() {
            return Ok(RestoreOutcome::NoSession);
        }
        self.write(|state, _| {
            if state.sign_in_attempt != attempt {
                return;
            }
            state.termination = None;
            state.session = SessionState::SigningIn;
            state.view_changed(ViewKey::Session);
        });
        // Before the session is used at all: a server too old for this app keeps it as it is.
        // The setup status is not asked: it decides nothing here, and must not hold this up.
        let probed = match self.probe(server_url.clone(), false).await? {
            Ok(_) => true,
            Err(error) => match too_old_name(&error) {
                Some(name) => {
                    let name = (!name.is_empty()).then(|| name.to_owned());
                    let current = self.write(|state, _| {
                        if state.sign_in_attempt != attempt {
                            return false;
                        }
                        state.reset_signed_out();
                        true
                    });
                    return Ok(if current {
                        RestoreOutcome::TooOld {
                            url: server_url,
                            name,
                        }
                    } else {
                        RestoreOutcome::NoSession
                    });
                }
                // No answer at all: the refresh would only wait for the same again.
                None if matches!(
                    &*error.code.as_str(),
                    client_codes::CLIENT_UNREACHABLE | client_codes::CLIENT_TLS
                ) =>
                {
                    let current = self.write(|state, _| {
                        if state.sign_in_attempt != attempt {
                            return false;
                        }
                        state.reset_signed_out();
                        true
                    });
                    return Ok(if current {
                        RestoreOutcome::Unreachable {
                            error: error.view(),
                        }
                    } else {
                        RestoreOutcome::NoSession
                    });
                }
                // Not known: the restore goes on, and says what it finds.
                None => {
                    log::info!("probing the server to restore: {error}");
                    false
                }
            },
        };
        if self.read(|state| state.sign_in_attempt != attempt) {
            return Ok(RestoreOutcome::NoSession);
        }
        let restored = async {
            let body = wire::RefreshRequestDto {
                refresh_token: None,
            };
            let refreshed = services.backend.auth_controller_refresh(body).await?;
            let profile = services.backend.user_controller_get_profile().await?;
            Ok::<_, crate::backend::BackendError>((refreshed, profile))
        }
        .await;
        match restored {
            Ok((refreshed, profile)) => {
                if !self.signed_in(&services, &refreshed.access_token, profile, attempt) {
                    // A newer attempt (a sign-in, a sign-out, a cancel) owns the session. Say
                    // "sign in": the screen follows core's session, not this outcome.
                    return Ok(RestoreOutcome::NoSession);
                }
                // The settings (its name, file limit, registration mode and the rest) that
                // capabilities and screens read are there from the probe above, for the whole
                // session. One that failed is tried once more, as best-effort as the sign-in
                // screen's: a failure leaves the restored session exactly as it is, and an
                // answer that arrives after the session ended writes nothing (`probe` checks
                // the epoch).
                if !probed && let Err(error) = self.probe_server(server_url.clone()).await {
                    log::info!("probing the restored server: {error}");
                }
                Ok(RestoreOutcome::SignedIn)
            }
            Err(error) => {
                let refused = matches!(error.status, 401 | 403);
                // The refusal's code says why, when the server does (a banned or deleted account);
                // it only picks one of our sentences.
                let reason = SignOutReason::from_wire(&error.code.as_str());
                let current = self.write(|state, _| {
                    if state.sign_in_attempt != attempt {
                        return false;
                    }
                    if refused {
                        state.end_session(reason);
                    } else {
                        state.reset_signed_out();
                    }
                    true
                });
                if !current {
                    return Ok(RestoreOutcome::NoSession);
                }
                if refused {
                    Ok(RestoreOutcome::Refused)
                } else {
                    Ok(RestoreOutcome::Unreachable {
                        error: error.view(),
                    })
                }
            }
        }
    }

    /// Ends the session and forgets everything from it.
    pub async fn sign_out(&self) -> Result<(), CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("signing out"))?
            .clone();
        let epoch = self.read(|state| state.session_epoch);
        // A restore or sign-in still running is stale from here on, and a reason the session
        // heard of is not this sign-out's.
        let _ = self.supersede_sign_in(|state| {
            state.sign_in_attempt += 1;
            state.sign_in_is_new = false;
            state.termination = None;
            Some(())
        });
        // W4: a replay buffer the server keeps for us is stopped while the session can still say
        // so. A session that expired can't, and the server ends the buffer with the share (its
        // egress stops when the track goes).
        if self.read(|state| state.w4.replay_live) {
            self.write(|state, _| state.w4.replay_live = false);
            if let Err(error) = services
                .backend
                .livekit_controller_stop_replay_buffer()
                .await
            {
                log::warn!("stopping the replay buffer on sign-out: {error}");
            }
        }
        if self.read(|state| state.session_epoch != epoch) {
            return Ok(());
        }
        if let Err(error) = self.close_show_code().await {
            log::debug!("closing the sign-in code on sign-out: {error}");
        }
        // Before the session goes: leaving tells the server, and a call mustn't outlive a sign-out.
        if self.read(|state| state.voice.channel_id.is_some() || state.voice.room.is_some())
            && let Err(error) = self.leave_voice().await
        {
            log::warn!("leaving voice on sign-out: {error}");
        }
        if self.read(|state| state.session_epoch != epoch) {
            return Ok(());
        }
        services.realtime.disconnect();
        let body = wire::LogoutRequestDto {
            refresh_token: None,
        };
        if let Err(error) = services.backend.auth_controller_logout(body).await {
            log::warn!("logout failed, signing out here anyway: {error}");
        }
        if self.read(|state| state.session_epoch != epoch) {
            return Ok(());
        }
        self.write(|state, _| {
            state.reset_signed_out();
            state.sign_out_reason = Some(SignOutReason::SignedOut);
        });
        Ok(())
    }

    /// Stops waiting for a restore (or sign-in) that is running: its result will write nothing.
    /// A session that is still stored stays stored; core is signed out, with no reason, for the
    /// caller to offer "sign in again" or a retry. Nothing while signed in. The request itself
    /// isn't aborted (the session would stay at `SigningIn`), only made stale.
    pub fn cancel_restore(&self) {
        let _ = self.supersede_sign_in(|state| {
            state.take_over_sign_in();
            Some(())
        });
    }

    /// Why the last session ended, while signed out. `None` before any session has.
    pub fn last_sign_out(&self) -> Option<SignOutReason> {
        self.read(|state| state.sign_out_reason)
    }

    /// Asks a server about itself before signing in: whether it answers at all, and its name. Points
    /// the backend at `server_url`, as `sign_in` does. An answer that changes what core knows of
    /// the server ([`Self::server_info`], [`Self::register_requirements`]) announces
    /// `ViewKey::Session`. An answer for a session that has ended since, or for a server no longer
    /// in use, is returned but writes and announces nothing.
    pub async fn probe_server(&self, server_url: String) -> Result<ServerInfo, CoreError> {
        let url = canonical_server(&server_url)?;
        match self.probe(server_url, true).await? {
            Ok(info) => Ok(info),
            Err(error) => Err(match too_old_name(&error) {
                Some(name) => CoreError::Failed {
                    message: server_too_old_text(&url, Some(name)),
                },
                None => failed(error),
            }),
        }
    }

    fn note_too_old(&self, url: &str, name: Option<&str>) {
        self.write(|state, _| match name {
            Some(name) => {
                state.auth.too_old.insert(url.to_owned(), name.to_owned());
            }
            None => {
                state.auth.too_old.remove(url);
            }
        });
    }

    /// [`ProbeOutcome::TooOld`] for `server_url`, when the last answer about it said so. Asks
    /// nothing: an address never asked about is not known, and `None`.
    pub fn known_too_old(&self, server_url: &str) -> Option<ProbeOutcome> {
        let url = canonical_server(server_url).ok()?;
        let name = self.read(|state| state.auth.too_old.get(&url).cloned())?;
        let name = (!name.is_empty()).then_some(name);
        Some(ProbeOutcome::TooOld { url, name })
    }

    /// Refuses a sign-in of any kind to a server known to be too old, in the session and in the
    /// error returned. Nothing while signed in: that session is not this one's to end.
    pub(crate) fn refuse_too_old_sign_in(&self, server_url: &str) -> Result<(), CoreError> {
        let Some(ProbeOutcome::TooOld { url, name }) = self.known_too_old(server_url) else {
            return Ok(());
        };
        let message = server_too_old_text(&url, name.as_deref());
        let _ = self.supersede_sign_in(|state| {
            if matches!(state.session, SessionState::SignedIn { .. }) {
                return None;
            }
            state.take_over_sign_in();
            state.session = SessionState::SignInFailed {
                error: ErrorView {
                    code: client_codes::CLIENT_SERVER_TOO_OLD.into(),
                    message: message.clone(),
                    retryable: false,
                    retry_after_ms: None,
                },
            };
            state.view_changed(ViewKey::Session);
            Some(())
        });
        Err(CoreError::Failed { message })
    }

    /// [`Self::probe_server`], with the failure said the way a connect screen needs it: nothing
    /// there, a TLS failure, not a Semaphore server, or the server's own error. `Err` only when
    /// this core has no backend.
    pub async fn check_server(&self, server_url: String) -> Result<ProbeOutcome, CoreError> {
        let url = canonical_server(&server_url)?;
        Ok(match self.probe(server_url, true).await? {
            Ok(info) => ProbeOutcome::Ok { info },
            Err(error) => probe_failure(url, &error),
        })
    }

    /// `ask_setup` is off for a restore, which has no use for the answer.
    pub(crate) async fn probe(
        &self,
        server_url: String,
        ask_setup: bool,
    ) -> Result<Result<ServerInfo, BackendError>, CoreError> {
        let services = self.services().ok_or_else(|| unavailable("the backend"))?;
        let url = canonical_server(&server_url)?;
        services.backend.set_server_url(url.clone());
        let epoch = self.write(|state, _| {
            state.use_server(&url);
            state.session_epoch
        });
        let settings = services
            .backend
            .instance_controller_get_public_settings()
            .await;
        let settings = match settings {
            Ok(settings) => settings,
            Err(error) => return Ok(Err(error)),
        };
        let asked = services.backend.role_styles_anonymously(url.clone());
        let too_old = server_is_too_old(settings.api_level, asked).await;
        self.note_too_old(&url, too_old.then_some(settings.name.as_str()));
        if too_old {
            return Ok(Err(server_too_old_error(settings.name)));
        }
        // An instance with no users yet must be set up in a browser: the native app doesn't run
        // the wizard. A server that can't say (a failed read) is set up as far as this client can
        // tell, and the settings above still stand.
        let needs_setup = ask_setup
            && match services.backend.onboarding_controller_get_status().await {
                Ok(status) => status.needs_setup,
                Err(error) => {
                    log::info!("the server's setup status: {error}");
                    false
                }
            };
        let info = ServerInfo::from_settings(url, &settings, needs_setup);
        let notes =
            settings.encrypted_dms == Some(true) && settings.device_link_notes == Some(true);
        self.write(|state, _| {
            state.device_link.join.notes_at = notes.then(|| info.url.clone());
            if state.session_epoch != epoch || state.auth.server_url.as_deref() != Some(&info.url) {
                return;
            }
            if state.auth.server_info.as_ref() != Some(&info) {
                state.server_probed(&info);
                state.view_changed(ViewKey::Session);
            }
        });
        Ok(Ok(info))
    }

    /// [`Self::check_server`] for a server other than the one in use, say before changing to it:
    /// asked anonymously by a throwaway client (no token, no cookie, no name), so the session, the
    /// server in use and every view stay as they are, whenever the answer arrives. A caller that
    /// then wants the server calls [`Self::adopt_server`] with the `info`.
    pub async fn test_server(&self, url: String) -> Result<ProbeOutcome, CoreError> {
        let services = self.services().ok_or_else(|| unavailable("the backend"))?;
        let url = canonical_server(&url)?;
        Ok(match services.backend.probe_other(url.clone()).await {
            Ok(info) => {
                self.note_too_old(&url, None);
                ProbeOutcome::Ok { info }
            }
            Err(error) => {
                if let Some(name) = too_old_name(&error) {
                    self.note_too_old(&url, Some(name));
                }
                probe_failure(url, &error)
            }
        })
    }

    /// Makes the server a successful [`Self::test_server`] found the one in use, with no second
    /// request: the backend is pointed at it, as `sign_in` does, and what it said is kept as the
    /// probe's answer. Does nothing while signed in (sign out first), so a late call can't move a
    /// live session to another server.
    pub fn adopt_server(&self, info: ServerInfo) {
        let Some(services) = self.services() else {
            return;
        };
        if matches!(self.session(), SessionState::SignedIn { .. }) {
            return;
        }
        let adopted = self.supersede_sign_in(|state| {
            if matches!(state.session, SessionState::SignedIn { .. }) {
                return None;
            }
            state.sign_out_reason = None;
            // A restore or sign-in still running is for the server left behind.
            state.take_over_sign_in();
            if state.auth.server_info.as_ref() != Some(&info) {
                state.server_probed(&info);
                state.view_changed(ViewKey::Session);
            } else {
                state.use_server(&info.url);
            }
            Some(())
        });
        if adopted.is_some() {
            services.backend.set_server_url(info.url);
        }
    }

    /// Whether this computer's password store holds the session: `Unknown` until the store has
    /// been read or written.
    pub fn session_storage(&self) -> SessionStorage {
        self.services().map_or(SessionStorage::Unknown, |services| {
            services.backend.session_storage()
        })
    }

    /// Reads the session stored for `server_url` again, when a restore found none because the store
    /// couldn't be read (`NoSession`, and [`Self::session_storage`] is `Unavailable`). `Stored`
    /// when the store answered this time: restore again. Changes nothing else, and leaves a
    /// session in use alone.
    pub async fn reread_session(&self, server_url: String) -> Result<SessionStorage, CoreError> {
        let services = self.services().ok_or_else(|| unavailable("the backend"))?;
        let url = canonical_server(&server_url)?;
        Ok(services.backend.reread_session(url).await)
    }

    /// What the last probe of the server in use said, if it has been probed.
    pub fn server_info(&self) -> Option<ServerInfo> {
        self.read(|state| state.auth.server_info.clone())
    }

    pub fn session(&self) -> SessionState {
        self.read(|state| state.session.clone())
    }
}

/// The address core stores and points the backend at: the parser's canonical origin, whatever
/// the caller passed (a saved URL, or a typed one the screen already split).
fn canonical_server(server_url: &str) -> Result<String, CoreError> {
    let input = split_server_input(server_url, ServerScheme::Https);
    canonical_server_url(&input).map_err(|error| CoreError::Failed {
        message: error.to_string(),
    })
}

/// What a failed probe means for the person typing the address.
pub(crate) fn probe_failure(url: String, error: &BackendError) -> ProbeOutcome {
    if let Some(name) = too_old_name(error) {
        let name = (!name.is_empty()).then(|| name.to_owned());
        return ProbeOutcome::TooOld { url, name };
    }
    let code = error.code.as_str();
    match (error.status, code.as_ref()) {
        (0, client_codes::CLIENT_TLS) => ProbeOutcome::TlsRefused {
            message: error.message.clone(),
        },
        (0, client_codes::CLIENT_UNREACHABLE) => ProbeOutcome::Unreachable {
            message: error.message.clone(),
        },
        // A success that isn't the settings JSON, or no such route at all: every Semaphore server
        // has `/instance/public-settings`.
        (0, client_codes::CLIENT_INVALID_RESPONSE) | (404, _) => ProbeOutcome::NotSemaphore,
        _ => ProbeOutcome::Failed {
            error: error.view(),
        },
    }
}

#[cfg(test)]
mod probe_tests {
    use super::*;
    use semaphore_wire::enums::ErrorCode;

    fn at() -> String {
        "https://chat.example".into()
    }

    fn error(status: u16, code: &str) -> BackendError {
        BackendError {
            status,
            code: ErrorCode::Unknown(code.into()),
            message: "why".into(),
            retryable: false,
            retry_after_ms: None,
        }
    }

    #[test]
    fn each_failure_reads_as_what_it_means() {
        assert_eq!(
            probe_failure(at(), &error(0, client_codes::CLIENT_TLS)),
            ProbeOutcome::TlsRefused {
                message: "why".into()
            }
        );
        assert_eq!(
            probe_failure(at(), &error(0, client_codes::CLIENT_UNREACHABLE)),
            ProbeOutcome::Unreachable {
                message: "why".into()
            }
        );
        assert_eq!(
            probe_failure(at(), &error(0, client_codes::CLIENT_INVALID_RESPONSE)),
            ProbeOutcome::NotSemaphore
        );
        assert_eq!(
            probe_failure(at(), &error(404, "UNKNOWN")),
            ProbeOutcome::NotSemaphore
        );
        // A server code at status 0 is no transport failure; nor is a 500 a different server.
        for (status, code) in [(0, "UNKNOWN"), (500, "UNKNOWN"), (503, "CLIENT_TLS")] {
            let failure = error(status, code);
            assert_eq!(
                probe_failure(at(), &failure),
                ProbeOutcome::Failed {
                    error: failure.view()
                },
                "{status} {code}"
            );
        }
    }
}
