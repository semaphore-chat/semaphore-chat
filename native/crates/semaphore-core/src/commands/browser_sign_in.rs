//! Sign in with browser (PKCE): the app's half. Unit W3-core.
//!
//! Core makes the PKCE verifier and `state` and hands back the instance's `/#/desktop-login` URL
//! for the app to open. The user signs in there and approves, and the page hands the code back
//! one of two ways (RFC 8252):
//!
//! - **Loopback** (desktop, section 7.3, [`Core::start_browser_sign_in`]): the platform's
//!   [`Loopback`] binds a one-shot listener on `127.0.0.1`, and the page sends the browser to
//!   `http://127.0.0.1:<port>/callback?code=...&state=...`.
//! - **App link** (Android, section 7.1, [`Core::start_app_browser_sign_in`]): the page sends the
//!   browser to an intent for the app's package, which opens
//!   `app.semaphorechat.android://sign-in?code=...&state=...` in the app; the app hands it to
//!   [`Core::finish_browser_sign_in`]. An Android app in the
//!   background can be frozen while the browser is in front, so it can't count on a listener,
//!   and the intent brings the user back to the app.
//!
//! Either way core takes only the attempt's `state`, then redeems the code with the verifier,
//! which never leaves core.
//!
//! One attempt at a time, numbered: starting one, cancelling, a password sign-in or a change of
//! server ends the one before, and whatever it was still waiting for is dropped when it arrives.
//! The listener closes as soon as a code (or a cancel from the browser) arrives, at the timeout,
//! or when the attempt ends. A code being redeemed can't be cancelled: the server has made a
//! session for it by the time it answers.

use std::collections::HashMap;
use std::sync::Arc;

use crate::client::{Core, Effect, State};
use crate::model::{
    BrowserSignInFailure, BrowserSignInView, InvitePreviewView, ServerInfo, SessionState, ViewKey,
};
use crate::pkce::{self, Callback, Secret};
use crate::platform::{CoreError, Loopback, LoopbackListener, LoopbackPage};
use crate::resync::unavailable;
use semaphore_wire::types as wire;

/// How long the app waits for the browser: long enough to sign in from scratch.
pub const BROWSER_SIGN_IN_TIMEOUT_MS: u64 = 10 * 60 * 1000;

/// What outlives a session: the server in use and what was learned of it before signing in.
#[derive(Default)]
pub struct AuthState {
    /// The server set last, by a probe, sign-in or restore.
    pub(crate) server_url: Option<String>,
    /// What the last probe of `server_url` said.
    pub(crate) server_info: Option<ServerInfo>,
    /// The addresses last found too old for this app, with their names (maybe empty). No sign-in
    /// or registration is sent to one. An answer that doesn't say so takes it out again.
    pub(crate) too_old: HashMap<String, String>,
    pub(crate) loopback: Option<Arc<dyn Loopback>>,
    /// The number of the newest attempt. Anything carrying another is over.
    pub(crate) attempt: u64,
    pub(crate) browser: BrowserSignInView,
    /// The newest attempt's listener and secrets, while it waits.
    pub(crate) waiting: Option<Attempt>,
    /// Invite previews, by code.
    pub(crate) invites: HashMap<String, InvitePreviewView>,
}

pub(crate) struct Attempt {
    number: u64,
    back: Back,
    verifier: Secret,
    state: Secret,
    server_url: String,
    deadline_ms: u64,
}

/// How an attempt's code comes back.
enum Back {
    /// To this loopback listener.
    Listener(Arc<dyn LoopbackListener>),
    /// In an app link, to `Core::finish_browser_sign_in`. Notified when the attempt ends, so its
    /// timeout stops waiting.
    App(Arc<tokio::sync::Notify>),
}

impl Back {
    fn close(&self) {
        match self {
            Self::Listener(listener) => listener.close(),
            Self::App(ended) => ended.notify_one(),
        }
    }
}

/// Which way an attempt being started takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Via {
    Loopback,
    App,
}

impl State {
    /// Requests go to this server from now on. Another server's invites and attempt are over.
    pub(crate) fn use_server(&mut self, server_url: &str) {
        let url = server_url.trim().trim_end_matches('/').to_owned();
        if self.auth.server_url.as_deref() == Some(url.as_str()) {
            return;
        }
        self.auth.server_url = Some(url);
        self.auth.server_info = None;
        let codes: Vec<String> = self.auth.invites.drain().map(|(code, _)| code).collect();
        for code in codes {
            self.view_changed(ViewKey::InvitePreview { code });
        }
        self.end_attempt();
        self.end_code_sign_in(true);
    }

    pub(crate) fn server_probed(&mut self, info: &ServerInfo) {
        self.use_server(&info.url);
        let before = self.auth.server_info.replace(info.clone());
        // The admin area's sign-in page is offered by what the server can do: a probe answered
        // after the area was opened has to reach it (`instance_admin_caps`).
        let had = before.is_some_and(|before| before.provider_support);
        if self.me.is_some() && had != info.provider_support {
            self.view_changed(ViewKey::InstancePermissions);
        }
    }

    /// Ends the waiting attempt, if any, and closes its listener. Not one being redeemed.
    fn end_attempt(&mut self) {
        if matches!(self.auth.browser, BrowserSignInView::Redeeming) {
            return;
        }
        self.auth.attempt += 1;
        if let Some(attempt) = self.auth.waiting.take() {
            attempt.back.close();
        }
        if !matches!(self.auth.browser, BrowserSignInView::Idle) {
            self.auth.browser = BrowserSignInView::Idle;
            self.view_changed(ViewKey::BrowserSignIn);
        }
    }

    fn browser_failed(&mut self, reason: BrowserSignInFailure) {
        self.auth.browser = BrowserSignInView::Failed { reason };
        self.view_changed(ViewKey::BrowserSignIn);
    }
}

impl Core {
    /// The listener sign in with browser uses. Without one, `start_browser_sign_in` is
    /// unavailable.
    pub fn set_loopback(&self, loopback: Arc<dyn Loopback>) {
        self.write(|state, _| state.auth.loopback = Some(loopback));
    }

    /// Starts a browser sign-in against the server set last, replacing any attempt still waiting,
    /// with the code coming back to the [`Loopback`] listener (desktop). Returns the URL to open
    /// in the browser. It carries the attempt's `state`: open it, never log it.
    pub async fn start_browser_sign_in(&self) -> Result<String, CoreError> {
        self.start_attempt(Via::Loopback).await
    }

    /// As [`Core::start_browser_sign_in`], but the page hands the code back in an app link
    /// (`app.semaphorechat.android://sign-in?...`, through an intent for the Android app's package), which the
    /// app passes to [`Core::finish_browser_sign_in`]. Needs no loopback. Refused, and failed as
    /// `NotOffered`, on a server that doesn't say `appBrowserLogin`.
    pub async fn start_app_browser_sign_in(&self) -> Result<String, CoreError> {
        self.start_attempt(Via::App).await
    }

    async fn start_attempt(&self, via: Via) -> Result<String, CoreError> {
        self.services()
            .ok_or_else(|| unavailable("sign in with browser"))?;
        self.cancel_code_sign_in();
        if let Some(url) = self.read(|state| state.auth.server_url.clone()) {
            self.refuse_too_old_sign_in(&url)?;
        }
        let (loopback, server_url, info, number) = self.write(|state, _| {
            if matches!(state.session, SessionState::SignedIn { .. }) {
                return Err(CoreError::Failed {
                    message: "already signed in".into(),
                });
            }
            if matches!(state.auth.browser, BrowserSignInView::Redeeming) {
                return Err(CoreError::Failed {
                    message: "a browser sign-in is finishing".into(),
                });
            }
            let loopback = match via {
                Via::Loopback => Some(
                    state
                        .auth
                        .loopback
                        .clone()
                        .ok_or_else(|| unavailable("sign in with browser"))?,
                ),
                Via::App => None,
            };
            let server_url = state
                .auth
                .server_url
                .clone()
                .ok_or_else(|| CoreError::Failed {
                    message: "no server is set".into(),
                })?;
            state.end_attempt();
            Ok((
                loopback,
                server_url,
                state.auth.server_info.clone(),
                state.auth.attempt,
            ))
        })?;
        let info = match info {
            Some(info) => info,
            None => self.probe_server(server_url.clone()).await?,
        };
        let current = |core: &Core| core.read(|state| state.auth.attempt == number);
        if !current(self) {
            return Err(replaced());
        }
        let offered = match via {
            Via::Loopback => info.browser_sign_in,
            Via::App => info.app_browser_sign_in,
        };
        if !offered {
            self.write(|state, _| {
                if state.auth.attempt == number {
                    state.browser_failed(BrowserSignInFailure::NotOffered);
                }
            });
            return Err(CoreError::Failed {
                message: "this server doesn't offer sign in with browser".into(),
            });
        }
        let secrets =
            pkce::random_token().and_then(|verifier| Ok((verifier, pkce::random_token()?)));
        let (verifier, attempt_state) = match secrets {
            Ok(secrets) => secrets,
            Err(message) => {
                self.write(|state, _| {
                    if state.auth.attempt == number {
                        state.browser_failed(BrowserSignInFailure::ListenFailed {
                            message: message.clone(),
                        });
                    }
                });
                return Err(CoreError::Failed { message });
            }
        };
        let (back, url) = match loopback {
            Some(loopback) => {
                let listener = match loopback.bind().await {
                    Ok(listener) => listener,
                    Err(error) => {
                        let message = error.to_string();
                        self.write(|state, _| {
                            if state.auth.attempt == number {
                                state.browser_failed(BrowserSignInFailure::ListenFailed {
                                    message: message.clone(),
                                });
                            }
                        });
                        return Err(error);
                    }
                };
                let url = pkce::sign_in_url(
                    &server_url,
                    &pkce::challenge(&verifier),
                    &attempt_state,
                    listener.port(),
                    info.provider.is_some(),
                );
                (Back::Listener(listener), url)
            }
            None => (
                Back::App(Arc::new(tokio::sync::Notify::new())),
                pkce::app_sign_in_url(
                    &server_url,
                    &pkce::challenge(&verifier),
                    &attempt_state,
                    info.provider.is_some(),
                ),
            ),
        };
        let effect = match back {
            Back::Listener(_) => Effect::BrowserSignIn(number),
            Back::App(_) => Effect::AppSignInDeadline(number),
        };
        // The way back, handed out again when the attempt was over before it began waiting.
        let unused = self.write(|state, now| {
            // Cancelled, or replaced, while the listener was starting.
            if state.auth.attempt != number || state.auth.server_url.as_deref() != Some(&server_url)
            {
                return Some(back);
            }
            let deadline_ms = now + BROWSER_SIGN_IN_TIMEOUT_MS;
            state.auth.waiting = Some(Attempt {
                number,
                back,
                verifier,
                state: attempt_state,
                server_url: server_url.clone(),
                deadline_ms,
            });
            state.auth.browser = BrowserSignInView::Waiting {
                expires_at_ms: deadline_ms,
            };
            state.view_changed(ViewKey::BrowserSignIn);
            state.push_effect(effect);
            None
        });
        if let Some(back) = unused {
            back.close();
            return Err(replaced());
        }
        Ok(url)
    }

    /// Stops waiting for the browser. During a redeem the login is abandoned and the result
    /// made stale.
    pub fn cancel_browser_sign_in(&self) {
        if self.read(|state| matches!(state.auth.browser, BrowserSignInView::Redeeming)) {
            let _ = self.supersede_sign_in(|state| {
                state.auth.browser = BrowserSignInView::Idle;
                state.view_changed(ViewKey::BrowserSignIn);
                state.take_over_sign_in();
                Some(())
            });
        } else {
            self.write(|state, _| state.end_attempt());
        }
    }

    /// `ViewKey::BrowserSignIn` says when to read again.
    pub fn browser_sign_in(&self) -> BrowserSignInView {
        self.read(|state| state.auth.browser.clone())
    }

    /// `Effect::BrowserSignIn`: answers the listener's requests until a code, a cancel from the
    /// browser, the timeout or the end of the attempt, then redeems the code.
    pub(crate) async fn run_browser_sign_in(&self, number: u64) {
        let Some((listener, port, attempt_state, deadline_ms)) = self.read(|state| {
            state
                .auth
                .waiting
                .as_ref()
                .filter(|attempt| attempt.number == number)
                .and_then(|attempt| match &attempt.back {
                    Back::Listener(listener) => Some((
                        listener.clone(),
                        listener.port(),
                        attempt.state.clone(),
                        attempt.deadline_ms,
                    )),
                    Back::App(_) => None,
                })
        }) else {
            return;
        };
        let code = loop {
            let remaining = deadline_ms.saturating_sub(self.now_ms());
            let request = if remaining == 0 {
                None
            } else {
                listener.next(remaining).await
            };
            let current = self.read(|state| state.auth.attempt == number);
            let Some(request) = request else {
                listener.close();
                self.write(|state, _| {
                    if state.auth.attempt == number {
                        state.auth.waiting = None;
                        state.browser_failed(BrowserSignInFailure::TimedOut);
                    }
                });
                return;
            };
            if !current {
                listener.reply(request.id, LoopbackPage::BadRequest);
                listener.close();
                return;
            }
            match pkce::check_callback(&request, port, &attempt_state) {
                Callback::Bad => {
                    // The path only: the query is where a code and `state` would be.
                    log::debug!(
                        "browser sign-in: refused {} {}",
                        request.method,
                        crate::platform::request_path(&request.target)
                    );
                    listener.reply(request.id, LoopbackPage::BadRequest);
                }
                Callback::Denied => {
                    listener.reply(request.id, LoopbackPage::Denied);
                    listener.close();
                    self.write(|state, _| {
                        if state.auth.attempt == number {
                            state.auth.waiting = None;
                            state.browser_failed(BrowserSignInFailure::Denied);
                        }
                    });
                    return;
                }
                Callback::Code(code) => {
                    listener.reply(request.id, LoopbackPage::SignedIn);
                    listener.close();
                    break code;
                }
            }
        };
        let Some((verifier, server_url)) = self.write(|state, _| {
            let attempt = state
                .auth
                .waiting
                .take_if(|attempt| attempt.number == number)?;
            state.auth.browser = BrowserSignInView::Redeeming;
            state.view_changed(ViewKey::BrowserSignIn);
            Some((attempt.verifier, attempt.server_url))
        }) else {
            return;
        };
        self.redeem(number, code, verifier, server_url).await;
    }

    /// `Effect::AppSignInDeadline`: an app-link attempt still waiting at its deadline times out.
    /// Stops waiting as soon as the attempt ends (a link came back, a cancel, a replacement).
    pub(crate) async fn run_app_sign_in_deadline(&self, number: u64) {
        let Some((ended, deadline_ms)) = self.read(|state| {
            state
                .auth
                .waiting
                .as_ref()
                .filter(|attempt| attempt.number == number)
                .and_then(|attempt| match &attempt.back {
                    Back::App(ended) => Some((ended.clone(), attempt.deadline_ms)),
                    Back::Listener(_) => None,
                })
        }) else {
            return;
        };
        let remaining = deadline_ms.saturating_sub(self.now_ms());
        let wait = tokio::time::timeout(
            std::time::Duration::from_millis(remaining),
            ended.notified(),
        );
        if wait.await.is_ok() {
            return;
        }
        self.write(|state, _| {
            if state.auth.attempt == number
                && state
                    .auth
                    .waiting
                    .as_ref()
                    .is_some_and(|attempt| attempt.number == number)
            {
                state.auth.waiting = None;
                state.browser_failed(BrowserSignInFailure::TimedOut);
            }
        });
    }

    /// An app link the browser sent back (`app.semaphorechat.android://sign-in?code=...&state=...`, or
    /// `error=access_denied` for Cancel), for the attempt [`Core::start_app_browser_sign_in`]
    /// started. Redeems the code and signs in; the outcome is [`Core::browser_sign_in`]'s. Says
    /// whether the link was the waiting attempt's: anything else (another attempt's `state`, a
    /// malformed link, no attempt waiting, a loopback attempt, past its deadline) is ignored and
    /// changes nothing. Never log `url`: it holds the code and `state`.
    pub async fn finish_browser_sign_in(&self, url: String) -> bool {
        let Some((number, attempt_state)) = self.read(|state| {
            state
                .auth
                .waiting
                .as_ref()
                .filter(|attempt| matches!(attempt.back, Back::App(_)))
                .map(|attempt| (attempt.number, attempt.state.clone()))
        }) else {
            log::debug!("browser sign-in: an app link came back with no attempt waiting for one");
            return false;
        };
        let code = match pkce::check_app_callback(&url, &attempt_state) {
            Callback::Bad => {
                log::debug!("browser sign-in: refused an app link");
                return false;
            }
            Callback::Denied => {
                return self.write(|state, _| {
                    let Some(attempt) = state
                        .auth
                        .waiting
                        .take_if(|attempt| attempt.number == number)
                    else {
                        return false;
                    };
                    attempt.back.close();
                    state.browser_failed(BrowserSignInFailure::Denied);
                    true
                });
            }
            Callback::Code(code) => code,
        };
        let Some((verifier, server_url)) = self.write(|state, now| {
            let attempt = state
                .auth
                .waiting
                .take_if(|attempt| attempt.number == number)?;
            attempt.back.close();
            if now >= attempt.deadline_ms {
                state.browser_failed(BrowserSignInFailure::TimedOut);
                return None;
            }
            state.auth.browser = BrowserSignInView::Redeeming;
            state.view_changed(ViewKey::BrowserSignIn);
            Some((attempt.verifier, attempt.server_url))
        }) else {
            return false;
        };
        self.redeem(number, code, verifier, server_url).await;
        true
    }

    async fn redeem(&self, number: u64, code: Secret, verifier: Secret, server_url: String) {
        let Some(services) = self.services().cloned() else {
            return;
        };
        let attempt = self
            .supersede_sign_in(|state| {
                state.sign_out_reason = None;
                let attempt = state.take_over_sign_in();
                state.sign_in_is_new = true;
                Some(attempt)
            })
            .expect("a redeem always changes state");
        let body = match (code.expose().parse(), verifier.expose().parse()) {
            (Ok(code), Ok(code_verifier)) => wire::DesktopLoginTokenRequestDto {
                code,
                code_verifier,
            },
            // Neither can happen: both were checked, or made, here. Say nothing of their values.
            _ => {
                self.write(|state, _| {
                    state.browser_failed(BrowserSignInFailure::ListenFailed {
                        message: "the sign-in code was malformed".into(),
                    })
                });
                return;
            }
        };
        let mut logged_in = false;
        let redeemed = async {
            let login = services
                .backend
                .auth_controller_redeem_desktop_login(body)
                .await?;
            logged_in = true;
            let profile = self.profile_of_new_sign_in(&services, attempt).await?;
            Ok::<_, crate::backend::BackendError>((login, profile))
        }
        .await;
        let superseded = self.read(|state| state.sign_in_attempt != attempt);
        let still = self.read(|state| {
            state.auth.attempt == number
                && state.sign_in_attempt == attempt
                && state.auth.server_url.as_deref() == Some(server_url.as_str())
                && !matches!(state.session, SessionState::SignedIn { .. })
        });
        let dropped = |core: &Self| {
            log::warn!("a browser sign-in finished after it was replaced; dropped");
            core.write(|state, _| {
                if matches!(state.auth.browser, BrowserSignInView::Redeeming) {
                    state.auth.browser = BrowserSignInView::Idle;
                    state.view_changed(ViewKey::BrowserSignIn);
                }
            });
        };
        match redeemed {
            Ok((login, profile)) if still => {
                self.write(|state, _| {
                    state.auth.browser = BrowserSignInView::Idle;
                    state.view_changed(ViewKey::BrowserSignIn);
                    state.reading.server_url = Some(server_url.clone());
                });
                self.signed_in(&services, &login.access_token, profile, attempt);
            }
            Ok(_) => dropped(self),
            // A failure a newer sign-in has replaced writes nothing either.
            Err(_) if superseded => dropped(self),
            Err(error) => {
                log::warn!("redeeming a browser sign-in failed: {error}");
                if logged_in {
                    self.abandon_if_current(attempt);
                }
                self.write(|state, _| {
                    if matches!(state.auth.browser, BrowserSignInView::Redeeming) {
                        state.browser_failed(BrowserSignInFailure::Refused {
                            error: error.view(),
                        });
                    }
                });
            }
        }
    }
}

fn replaced() -> CoreError {
    CoreError::Failed {
        message: "replaced by another sign-in".into(),
    }
}
