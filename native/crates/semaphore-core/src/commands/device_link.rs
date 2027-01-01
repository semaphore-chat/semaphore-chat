//! Signing in with a code: a signed-in device shows a code, a new device reads it, the first one
//! approves, and the new one gets a session of its own. Both halves are here; each has one view
//! ([`crate::model::ShowCodeView`], [`crate::model::CodeSignInView`]).
//!
//! Each half numbers its attempts. Leaving a step takes a new number, so an answer that arrives
//! afterwards changes nothing, and the signed-in side closes its code on the server. Both ask the
//! server every [`POLL_MS`] while their screen is shown ([`Core::set_show_code_shown`],
//! [`Core::set_code_sign_in_shown`]), and back off while it can't be reached.
//!
//! The secret, the letters, the code, the PKCE verifier and the digits are never logged, never
//! stored, and dropped with the step that needed them.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;

use crate::backend::{BackendError, client_codes};
use crate::client::{Core, Effect, Services, State};
use crate::commands::account::web_url;
use crate::commands::session::probe_failure;
use crate::compat::{server_too_old_text, too_old_name};
use crate::e2ee::account::Pair;
use crate::e2ee::scan::{self, Expected, Made};
use crate::e2ee::store::Account;
use crate::link_code::{self, LinkCode, LinkCodeError};
use crate::model::{
    CodeSignInFailure, CodeSignInStep, CodeSignInView, CodeToShow, Private, ProbeOutcome,
    ServerInfo, SessionState, ShowCodeStep, ShowCodeView, ViewKey,
};
use crate::pkce::{self, Secret};
use crate::platform::CoreError;
use crate::resync::unavailable;
use crate::wording::{self, DeviceKind};
use semaphore_e2ee::DeviceNote;
use semaphore_wire::enums::{ClientType, DeviceLinkPollStatus, DeviceLinkStatus};
use semaphore_wire::types as wire;

/// How often each side asks, while its screen is shown.
pub const POLL_MS: u64 = 2_000;
/// The longest wait between two tries while the server can't be reached.
pub const POLL_BACKOFF_MAX_MS: u64 = 30_000;
/// How long the new device tries to reach the server: the code's own life.
const CONNECT_MS: u64 = 5 * 60_000;
/// An approval can come at the last moment of the claim, and then has this long to be redeemed.
const APPROVED_GRACE_MS: u64 = 60_000;

/// Both halves' state.
#[derive(Default)]
pub struct DeviceLinkState {
    pub(crate) show: ShowState,
    pub(crate) join: JoinState,
}

pub(crate) struct ShowState {
    number: u64,
    view: ShowCodeView,
    /// The code open on the server.
    id: Option<String>,
    /// The approve button was pressed, so closing has to hear the server take it back, and
    /// nothing may say the device didn't get in.
    approval_sent: bool,
    /// What the device that read the code is.
    kind: DeviceKind,
    /// The keys the device that read the code said it has, from the answer that put up the
    /// question.
    note: Option<DeviceNote>,
    /// Whether "Show older messages too" can be offered with the question.
    older_offered: bool,
    /// Waiting to hear that.
    closing: bool,
    shown: bool,
    expires_at_ms: u64,
    wake: Arc<Notify>,
}

impl Default for ShowState {
    fn default() -> Self {
        Self {
            number: 0,
            view: ShowCodeView::default(),
            id: None,
            approval_sent: false,
            kind: DeviceKind::default(),
            note: None,
            older_offered: false,
            closing: false,
            shown: true,
            expires_at_ms: 0,
            wake: Arc::default(),
        }
    }
}

pub(crate) struct JoinState {
    number: u64,
    view: CodeSignInView,
    /// The server and what to present to it, until the claim is answered.
    pending: Option<Pending>,
    /// The code's server, as the screens write it.
    server: Option<String>,
    /// The server in use before the attempt moved to the code's, to go back to.
    before: Option<Before>,
    shown: bool,
    /// The server, as probed, that passes on the note about a new device's keys and has
    /// encrypted chats.
    pub(crate) notes_at: Option<String>,
    wake: Arc<Notify>,
    cancel: Arc<Notify>,
}

struct Before {
    server_url: Option<String>,
    server_info: Option<ServerInfo>,
}

impl Default for JoinState {
    fn default() -> Self {
        Self {
            number: 0,
            view: CodeSignInView::default(),
            pending: None,
            server: None,
            before: None,
            shown: true,
            notes_at: None,
            wake: Arc::default(),
            cancel: Arc::default(),
        }
    }
}

#[derive(Clone)]
struct Pending {
    server_url: String,
    presented: Presented,
}

#[derive(Clone)]
enum Presented {
    Secret(Secret),
    Letters(Secret),
}

/// What the watch loop does next.
enum Watch {
    Over,
    Hidden,
    Ask,
}

/// A server's address as the screens write it: `https` left out.
fn server_name(server_url: &str) -> String {
    server_url
        .strip_prefix("https://")
        .unwrap_or(server_url)
        .to_owned()
}

/// An address only this computer can reach.
fn local_host(server_url: &str) -> Option<String> {
    let url = url::Url::parse(server_url).ok()?;
    let local = match url.host()? {
        url::Host::Domain(domain) => {
            let domain = domain.trim_end_matches('.');
            domain == "localhost" || domain.ends_with(".localhost")
        }
        url::Host::Ipv4(address) => address.is_loopback() || address.is_unspecified(),
        url::Host::Ipv6(address) => address.is_loopback() || address.is_unspecified(),
    };
    local.then(|| url.host_str().unwrap_or_default().to_owned())
}

/// The wait, cut to the time left before `deadline_ms`.
fn within(wait: u64, now_ms: u64, deadline_ms: u64) -> u64 {
    match deadline_ms.saturating_sub(now_ms) {
        0 => wait.min(POLL_BACKOFF_MAX_MS),
        left => wait.min(left.max(POLL_MS)),
    }
}

/// Nothing says the request was refused: no answer, a server error, a limit, or an old copy of
/// the server during an update (a 404 that isn't about the code).
pub(crate) fn transient(error: &BackendError) -> bool {
    let code = error.code.as_str();
    match error.status {
        0 => code != client_codes::CLIENT_TLS && code != client_codes::CLIENT_INVALID_RESPONSE,
        404 => !code.starts_with("DEVICE_LINK_"),
        429 | 500.. => true,
        _ => false,
    }
}

/// The wait before the next try after `failures` in a row.
fn backoff(failures: u32, retry_after_ms: Option<u64>) -> u64 {
    let wait = POLL_MS.saturating_mul(1 << failures.min(8));
    wait.min(POLL_BACKOFF_MAX_MS)
        .max(retry_after_ms.unwrap_or(0))
}

fn seconds_ms(seconds: i64) -> u64 {
    u64::try_from(seconds).unwrap_or(0).saturating_mul(1000)
}

fn show_view(title: &str, body: impl Into<String>, step: ShowCodeStep) -> ShowCodeView {
    ShowCodeView {
        title: title.to_owned(),
        body: body.into(),
        alert: None,
        step,
    }
}

fn check_failed(alert: &str) -> ShowCodeView {
    ShowCodeView {
        alert: Some(alert.to_owned()),
        ..show_view(wording::SHOW_CODE_TITLE, "", ShowCodeStep::CheckFailed)
    }
}

fn switched_off() -> ShowCodeView {
    show_view(
        wording::SHOW_CODE_TITLE,
        wording::SHOW_CODE_JUST_OFF,
        ShowCodeStep::Off,
    )
}

fn expired() -> ShowCodeView {
    show_view(
        wording::SHOW_CODE_EXPIRED,
        wording::SHOW_CODE_EXPIRED_BODY,
        ShowCodeStep::Expired,
    )
}

fn could_not_tell(kind: DeviceKind) -> ShowCodeView {
    show_view(
        &kind.unknown(),
        wording::SHOW_CODE_UNKNOWN_BODY,
        ShowCodeStep::CouldNotTell,
    )
}

fn done(kind: DeviceKind, device_name: &str) -> ShowCodeView {
    show_view(
        &kind.signed_in(),
        wording::device_signed_in(device_name),
        ShowCodeStep::Done,
    )
}

/// What the device asks and, on a line of its own, the warning. With no digits there is no number
/// to compare.
fn confirm_body(kind: DeviceKind, device_name: &str, digits: &Private) -> String {
    let mut asks = wording::device_wants_in(device_name);
    if !digits.text().is_empty() {
        asks = format!("{asks} {}", kind.same_digits());
    }
    format!("{asks}\n{}", kind.warning())
}

fn device_kind(client_type: &ClientType) -> DeviceKind {
    match client_type {
        ClientType::MobileNative => DeviceKind::Phone,
        ClientType::Electron | ClientType::DesktopNative => DeviceKind::Computer,
        ClientType::Web => DeviceKind::Browser,
        _ => DeviceKind::Device,
    }
}

fn join_failed(
    failure: CodeSignInFailure,
    title: String,
    detail: Option<&str>,
    server: Option<String>,
) -> CodeSignInView {
    use CodeSignInFailure as F;
    let (scan_again, use_password) = match failure {
        F::Refused => (true, true),
        F::AlreadyUsed | F::Expired | F::TooManyTries | F::DidNotFinish => (true, false),
        F::Off => (false, true),
        F::NeedsNewerApp | F::ServerTooOld | F::Unusable => (false, false),
    };
    let named = server.as_deref().map(wording::code_server);
    let lines: Vec<&str> = detail.into_iter().chain(named.as_deref()).collect();
    CodeSignInView {
        title,
        body: lines.join("\n"),
        alert: None,
        step: CodeSignInStep::Failed {
            failure,
            server,
            scan_again,
            use_password,
        },
    }
}

impl State {
    fn set_show(&mut self, view: ShowCodeView) {
        if self.device_link.show.view != view {
            self.device_link.show.view = view;
            self.view_changed(ViewKey::ShowCode);
        }
    }

    /// Takes a new number: whatever the signed-in half was waiting for no longer counts.
    fn next_show(&mut self) -> u64 {
        let show = &mut self.device_link.show;
        show.number += 1;
        show.id = None;
        show.approval_sent = false;
        show.kind = DeviceKind::default();
        show.note = None;
        show.older_offered = false;
        show.closing = false;
        show.shown = true;
        show.wake.notify_one();
        show.wake = Arc::default();
        show.number
    }

    /// The code's last word: nothing left to watch or close.
    fn finish_show(&mut self, view: ShowCodeView) {
        self.next_show();
        self.set_show(view);
    }

    fn set_join(&mut self, view: CodeSignInView) {
        if self.device_link.join.view != view {
            self.device_link.join.view = view;
            self.view_changed(ViewKey::CodeSignIn);
        }
    }

    fn next_join(&mut self) -> u64 {
        let join = &mut self.device_link.join;
        join.number += 1;
        join.pending = None;
        join.server = None;
        join.shown = true;
        join.cancel.notify_one();
        join.wake.notify_one();
        join.cancel = Arc::default();
        join.wake = Arc::default();
        join.number
    }

    /// Ends the new device's attempt, unless it is past cancelling here (signing in: that needs
    /// [`Core::cancel_code_sign_in`], which abandons the login too). `keep_question`: a
    /// "Sign in to …?" not yet answered stays, as it has its own server.
    pub(crate) fn end_code_sign_in(&mut self, keep_question: bool) {
        // Whoever ends it here has chosen a server.
        self.device_link.join.before = None;
        if keep_question
            && matches!(
                self.device_link.join.view.step,
                CodeSignInStep::Confirm { .. }
            )
        {
            return;
        }
        if matches!(
            self.device_link.join.view.step,
            CodeSignInStep::Idle | CodeSignInStep::SigningIn { .. } | CodeSignInStep::SignedIn
        ) {
            return;
        }
        self.next_join();
        self.set_join(CodeSignInView::default());
    }

    /// Puts the server back as it was before the attempt, and returns it, for the caller to
    /// point the backend at (outside the lock).
    fn return_to_server(&mut self) -> Option<String> {
        let before = self.device_link.join.before.take()?;
        if before.server_url == self.auth.server_url {
            return None;
        }
        self.auth.server_url = before.server_url.clone();
        self.auth.server_info = before.server_info;
        let codes: Vec<String> = self.auth.invites.drain().map(|(code, _)| code).collect();
        for code in codes {
            self.view_changed(ViewKey::InvitePreview { code });
        }
        self.view_changed(ViewKey::Session);
        before.server_url
    }

    /// A link from outside must not replace an attempt under way.
    fn code_sign_in_under_way(&self) -> bool {
        matches!(
            self.device_link.join.view.step,
            CodeSignInStep::Connecting { .. }
                | CodeSignInStep::Waiting { .. }
                | CodeSignInStep::SigningIn { .. }
        )
    }

    pub(crate) fn code_sign_in_redeeming(&self) -> bool {
        matches!(
            self.device_link.join.view.step,
            CodeSignInStep::SigningIn { .. }
        )
    }

    /// The session ended: its code with it. A "Signed in as" not yet cleared goes too.
    pub(crate) fn device_link_signed_out(&mut self) {
        self.finish_show(ShowCodeView::default());
        if self.device_link.join.view.step == CodeSignInStep::SignedIn {
            self.next_join();
            self.set_join(CodeSignInView::default());
        }
    }
}

impl Core {
    // ----- the signed-in device --------------------------------------------------------------

    pub fn show_code(&self) -> ShowCodeView {
        self.read(|state| state.device_link.show.view.clone())
    }

    /// The dialog is on screen, or isn't. Nothing is asked of the server while it isn't; it is
    /// asked at once when it comes back.
    pub fn set_show_code_shown(&self, shown: bool) {
        self.write(|state, _| {
            let show = &mut state.device_link.show;
            if show.shown != shown {
                show.shown = shown;
                show.wake.notify_one();
            }
        });
    }

    /// "Show code", "Show a new code" and "try again": asks the server what it offers and how this
    /// account can prove it's them, before any password is asked for. Closes a code still open.
    pub async fn open_show_code(&self) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("signing in with a code")?;
        let old = self.read(|state| state.device_link.show.id.clone());
        let number = self.write(|state, _| {
            let number = state.next_show();
            state.set_show(show_view(
                wording::SHOW_CODE_TITLE,
                "",
                ShowCodeStep::Checking,
            ));
            number
        });
        self.close_on_server(&services, old).await;
        let current =
            |state: &State| state.device_link.show.number == number && state.session_epoch == epoch;
        if !self.read(current) {
            return Ok(());
        }
        let settings = services
            .backend
            .instance_controller_get_public_settings()
            .await;
        let off = show_view(
            wording::SHOW_CODE_TITLE,
            wording::CODE_OFF,
            ShowCodeStep::Off,
        );
        let view = match settings {
            Err(_) => check_failed(wording::SHOW_CODE_UNREACHABLE),
            Ok(settings) if settings.device_link_sign_in != Some(true) => off,
            Ok(_) => match services.backend.auth_methods_controller_methods().await {
                Err(_) => check_failed(wording::SHOW_CODE_UNREACHABLE),
                Ok(methods) => {
                    let password = methods.has_password && methods.password_sign_in;
                    let linked = methods.provider.is_some_and(|provider| provider.linked);
                    let browser_url = linked.then(|| {
                        self.read(|state| state.auth.server_url.clone())
                            .map(|server| web_url(&server, "/settings/sessions"))
                    });
                    let browser_url = browser_url.flatten();
                    match (password, browser_url) {
                        (false, None) => show_view(
                            wording::SHOW_CODE_TITLE,
                            if methods.password_sign_in {
                                wording::SHOW_CODE_NO_PROOF
                            } else {
                                wording::SHOW_CODE_NO_PROOF_PASSWORDS_OFF
                            },
                            ShowCodeStep::NoWayToProve,
                        ),
                        (password, browser_url) => show_view(
                            wording::SHOW_CODE_TITLE,
                            if password {
                                wording::SHOW_CODE_PROVE
                            } else {
                                wording::SHOW_CODE_PROVE_IN_BROWSER
                            },
                            ShowCodeStep::Prove {
                                password,
                                browser_url,
                                busy: false,
                            },
                        ),
                    }
                }
            },
        };
        self.write(|state, _| {
            if current(state) {
                state.set_show(view);
            }
        });
        Ok(())
    }

    /// The password entered in `Prove`: makes the code and starts watching it.
    pub async fn prove_with_password(&self, password: String) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("signing in with a code")?;
        let Some((number, prove)) = self.write(|state, _| {
            let mut view = state.device_link.show.view.clone();
            let ShowCodeStep::Prove {
                password: true,
                ref mut busy,
                ..
            } = view.step
            else {
                return None;
            };
            if *busy || password.is_empty() {
                return None;
            }
            *busy = true;
            view.alert = None;
            state.set_show(view.clone());
            Some((state.device_link.show.number, view))
        }) else {
            return Ok(());
        };
        let refused = |alert: &str| {
            let mut view = prove.clone();
            if let ShowCodeStep::Prove { ref mut busy, .. } = view.step {
                *busy = false;
            }
            view.alert = Some(alert.to_owned());
            view
        };
        let current =
            |state: &State| state.device_link.show.number == number && state.session_epoch == epoch;
        // Longer than any password the server takes.
        let Ok(password) = password.parse() else {
            self.write(|state, _| {
                if current(state) {
                    state.set_show(refused(wording::WRONG_PASSWORD));
                }
            });
            return Ok(());
        };
        let body = wire::StartDeviceLinkRequestDto {
            oidc_flow: None,
            password: Some(password),
            proof_nonce: None,
        };
        let started = services.backend.device_link_controller_start(body).await;
        let code = match started {
            Ok(code) => code,
            Err(error) => {
                let view = match (error.status, error.code.as_str().as_ref()) {
                    (_, "DEVICE_LINK_OFF") => switched_off(),
                    (403, "NO_PASSWORD" | "PASSWORD_SIGN_IN_OFF") => refused(error.words()),
                    (403, _) => refused(wording::WRONG_PASSWORD),
                    (429, _) => refused(wording::TOO_MANY_TRIES),
                    _ if transient(&error) => refused(wording::SHOW_CODE_UNREACHABLE),
                    _ => refused(error.words()),
                };
                self.write(|state, _| {
                    if current(state) {
                        state.set_show(view);
                    }
                });
                return Ok(());
            }
        };
        let orphan = self.write(|state, now| {
            if !current(state) {
                return Some(code.id.clone());
            }
            let server_url = code
                .server_url
                .clone()
                .or_else(|| state.auth.server_url.clone())
                .unwrap_or_default();
            let server_url = server_url.trim_end_matches('/').to_owned();
            if let Some(host) = local_host(&server_url) {
                state.finish_show(show_view(
                    wording::SHOW_CODE_LOCAL,
                    wording::address_is_local(&host),
                    ShowCodeStep::LocalAddress,
                ));
                return Some(code.id.clone());
            }
            let letters = link_code::format_typed_code(&code.user_code);
            let shown = CodeToShow {
                qr_text: Private::new(format!("{server_url}/#/link?v=1&s={}", code.secret)),
                server: server_name(&server_url),
                qr_label: Private::new(wording::code_label(&letters)),
                letters: Private::new(letters),
            };
            let show = &mut state.device_link.show;
            show.id = Some(code.id.clone());
            show.expires_at_ms = now + seconds_ms(code.expires_in_seconds);
            state.set_show(show_view(
                wording::SHOW_CODE_SCAN,
                wording::SHOW_CODE_SCAN_BODY,
                ShowCodeStep::Waiting { code: shown },
            ));
            state.push_effect(Effect::ShowCodeWatch(number));
            None
        });
        // Closed while it was being made, or no use showing: close it there too.
        if self.read(|state| state.session_epoch == epoch) {
            self.close_on_server(&services, orphan).await;
        }
        Ok(())
    }

    /// Best effort: an unapproved code signs nobody in, and runs out by itself.
    async fn close_on_server(&self, services: &Services, id: Option<String>) {
        if let Some(id) = id
            && let Err(error) = services.backend.device_link_controller_refuse(id).await
        {
            log::debug!("closing a sign-in code: {}", error.status);
        }
    }

    /// Whether the question about the scanned device can offer "Show older messages too": it
    /// said which keys it has, and this device is on its list.
    pub fn show_code_offers_older(&self) -> bool {
        self.read(|state| state.device_link.show.older_offered)
    }

    /// "Sign in this phone". The approval also lets that device into encrypted chats, where
    /// this one is on the list and the device said which keys it has. `older` is "Show older
    /// messages too", false unless [`Self::show_code_offers_older`].
    pub async fn approve_show_code(&self, older: bool) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("signing in with a code")?;
        let account = services
            .backend
            .e2ee_session()
            .map(|session| Account::new(&session.address, &session.user));
        let Some((number, id, sent_before)) = self.write(|state, now| {
            let ShowCodeStep::Scanned {
                device_name,
                digits,
                approve,
            } = state.device_link.show.view.step.clone()
            else {
                return None;
            };
            // "Don't sign in" is on its way.
            if state.device_link.show.closing {
                return None;
            }
            let id = state.device_link.show.id.clone()?;
            let sent_before = std::mem::replace(&mut state.device_link.show.approval_sent, true);
            let view = ShowCodeView {
                alert: None,
                step: ShowCodeStep::Approving {
                    device_name,
                    digits,
                    approve,
                },
                ..state.device_link.show.view.clone()
            };
            state.set_show(view);
            let show = &state.device_link.show;
            if let (Some(who), Some(note), true) = (account, show.note, state.e2ee.listed()) {
                let older = older && show.older_offered;
                state.e2ee.expect(Expected::new(who, note, older, now));
            }
            Some((state.device_link.show.number, id, sent_before))
        }) else {
            return Ok(());
        };
        let approved = services.backend.device_link_controller_approve(id).await;
        self.write(|state, _| {
            let show = &state.device_link.show;
            if show.number != number || show.closing || state.session_epoch != epoch {
                return;
            }
            let Err(error) = approved else {
                // The watch hears when the device is in.
                return;
            };
            let code = error.code.as_str();
            // Nothing was approved: refused outright, or the code is off or gone.
            if matches!(error.status, 400 | 403 | 429)
                || code.as_ref() == "DEVICE_LINK_OFF"
                || (code.as_ref() == "DEVICE_LINK_EXPIRED" && !sent_before)
            {
                state.e2ee.take_expected();
            }
            match code.as_ref() {
                "DEVICE_LINK_OFF" => state.finish_show(switched_off()),
                // An earlier approval may have arrived, and been used.
                "DEVICE_LINK_EXPIRED" if sent_before => {
                    let view = could_not_tell(state.device_link.show.kind);
                    state.finish_show(view);
                }
                "DEVICE_LINK_EXPIRED" => state.finish_show(expired()),
                // Approved already: the watch says how it went.
                _ if error.status == 409 => show.wake.notify_one(),
                _ => {
                    // It may have arrived: `approval_sent` stands, and the watch would say so.
                    let view = state.device_link.show.view.clone();
                    if let ShowCodeStep::Approving {
                        device_name,
                        digits,
                        approve,
                    } = view.step
                    {
                        state.set_show(ShowCodeView {
                            alert: Some(wording::SHOW_CODE_UNREACHABLE.to_owned()),
                            step: ShowCodeStep::Scanned {
                                device_name,
                                digits,
                                approve,
                            },
                            ..view
                        });
                    }
                }
            }
        });
        Ok(())
    }

    /// "Don't sign in", Cancel, Escape and leaving the screen: closes the dialog and the code on
    /// the server. After the approve button it takes the approval back, and if the device has
    /// signed in by then, or nothing says whether it did, or the server can't be told, the dialog
    /// stays and says so.
    pub async fn close_show_code(&self) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("signing in with a code")?;
        let (id, number, wait) = self.write(|state, _| {
            let show = &mut state.device_link.show;
            if show.closing {
                return (None, show.number, false);
            }
            let id = show.id.clone();
            if show.approval_sent && id.is_some() {
                show.closing = true;
                return (id, show.number, true);
            }
            state.finish_show(ShowCodeView::default());
            (id, state.device_link.show.number, false)
        });
        if !wait {
            self.close_on_server(&services, id).await;
            return Ok(());
        }
        let Some(id) = id else {
            return Ok(());
        };
        // Taken back with the approval, at once.
        self.read(|state| state.e2ee.take_expected());
        let closed = services.backend.device_link_controller_refuse(id).await;
        self.write(|state, now| {
            let show = &mut state.device_link.show;
            if show.number != number || state.session_epoch != epoch {
                return;
            }
            let (kind, over) = (show.kind, now >= show.expires_at_ms);
            match closed {
                // Too late: it has signed in.
                // The approval stays taken back, so the device is asked about.
                Err(error) if error.status == 409 => {
                    let name = match &show.view.step {
                        ShowCodeStep::Scanned { device_name, .. }
                        | ShowCodeStep::Approving { device_name, .. } => device_name.clone(),
                        _ => return,
                    };
                    state.finish_show(done(kind, &name));
                }
                Err(error) if error.code.as_str() == "DEVICE_LINK_EXPIRED" => {
                    state.finish_show(could_not_tell(kind));
                }
                // The code can't still be there, and the dialog must be closable.
                Err(error) if transient(&error) && over => {
                    state.finish_show(could_not_tell(kind));
                }
                Err(error) if transient(&error) => {
                    show.closing = false;
                    show.wake.notify_one();
                    let view = ShowCodeView {
                        alert: Some(wording::SHOW_CODE_UNREACHABLE.to_owned()),
                        ..show.view.clone()
                    };
                    state.set_show(view);
                }
                _ => state.finish_show(ShowCodeView::default()),
            }
        });
        Ok(())
    }

    /// `Effect::ShowCodeWatch`.
    pub(crate) async fn run_show_code_watch(&self, number: u64) {
        let Some(services) = self.services().cloned() else {
            return;
        };
        let Some((wake, epoch)) = self.read(|state| {
            (state.device_link.show.number == number)
                .then(|| (state.device_link.show.wake.clone(), state.session_epoch))
        }) else {
            return;
        };
        let mut delay = POLL_MS;
        let mut failures = 0;
        loop {
            let _ = tokio::time::timeout(Duration::from_millis(delay), wake.notified()).await;
            let next = |state: &State| {
                let show = &state.device_link.show;
                if show.number != number || state.session_epoch != epoch {
                    Watch::Over
                } else if show.closing || (!show.shown && !show.approval_sent) {
                    Watch::Hidden
                } else {
                    Watch::Ask
                }
            };
            loop {
                match self.read(next) {
                    Watch::Over => return,
                    Watch::Hidden => wake.notified().await,
                    Watch::Ask => break,
                }
            }
            let Some(id) = self.read(|state| state.device_link.show.id.clone()) else {
                return;
            };
            let status = services.backend.device_link_controller_status(id).await;
            delay = match &status {
                Ok(_) => {
                    failures = 0;
                    POLL_MS
                }
                Err(error) => {
                    failures += 1;
                    let expires_at_ms = self.read(|state| state.device_link.show.expires_at_ms);
                    within(
                        backoff(failures, error.retry_after_ms),
                        self.now_ms(),
                        expires_at_ms,
                    )
                }
            };
            self.write(|state, now| {
                if state.device_link.show.number != number
                    || state.session_epoch != epoch
                    || state.device_link.show.closing
                {
                    return;
                }
                state.show_code_status(status, now);
            });
        }
    }

    // ----- the new device --------------------------------------------------------------------

    pub fn code_sign_in(&self) -> CodeSignInView {
        self.read(|state| state.device_link.join.view.clone())
    }

    /// The waiting screen is visible, or isn't.
    pub fn set_code_sign_in_shown(&self, shown: bool) {
        self.write(|state, _| {
            let join = &mut state.device_link.join;
            if join.shown != shown {
                join.shown = shown;
                join.wake.notify_one();
            }
        });
    }

    /// The text of a scanned QR code. `Err` is a hint to show while scanning goes on: nothing
    /// changed. Never log `text`.
    pub fn scan_sign_in_code(&self, text: String) -> Result<(), CoreError> {
        self.refuse_code_while_signed_in()?;
        match link_code::read_web_link(&text) {
            Ok(code) => self.accept_code(code, false),
            Err(LinkCodeError::NeedsNewerApp) => self.code_needs_newer_app(),
            Err(LinkCodeError::NotOurs) => {
                return Err(CoreError::Failed {
                    message: wording::NOT_A_SIGN_IN_CODE.into(),
                });
            }
        }
        Ok(())
    }

    /// A sign-in link another app opened this one with: always asked about first. `Ok(false)`: not
    /// a sign-in link, nothing changed. Never log `url`.
    pub fn open_sign_in_link(&self, url: String) -> Result<bool, CoreError> {
        let code = link_code::read_opened_link(&url);
        if matches!(code, Err(LinkCodeError::NotOurs)) {
            return Ok(false);
        }
        if self.read(State::code_sign_in_under_way) {
            return Ok(true);
        }
        self.refuse_code_while_signed_in()?;
        match code {
            Ok(code) => self.accept_code(code, true),
            Err(_) => self.code_needs_newer_app(),
        }
        Ok(true)
    }

    /// The typed letters, for the server in use (the sign-in screen's). `Err` says why nothing
    /// started.
    pub fn type_sign_in_code(&self, letters: String) -> Result<(), CoreError> {
        self.refuse_code_while_signed_in()?;
        let failed = |message: &str| CoreError::Failed {
            message: message.into(),
        };
        let letters = link_code::read_typed_code(&letters)
            .ok_or_else(|| failed(wording::NOT_A_SIGN_IN_CODE))?;
        let server_url = self
            .read(|state| state.auth.server_url.clone())
            .ok_or_else(|| failed("no server is set"))?;
        self.start_code_sign_in(Pending {
            server_url,
            presented: Presented::Letters(letters),
        });
        Ok(())
    }

    fn refuse_code_while_signed_in(&self) -> Result<(), CoreError> {
        self.services()
            .ok_or_else(|| unavailable("signing in with a code"))?;
        let refusal = self.read(|state| {
            if matches!(state.session, SessionState::SignedIn { .. }) {
                Some(wording::ALREADY_SIGNED_IN)
            } else {
                state
                    .code_sign_in_redeeming()
                    .then_some(wording::ALREADY_SIGNING_IN)
            }
        });
        match refusal {
            Some(message) => Err(CoreError::Failed {
                message: message.into(),
            }),
            None => Ok(()),
        }
    }

    fn code_needs_newer_app(&self) {
        let back = self.write(|state, _| {
            state.next_join();
            let back = state.return_to_server();
            state.set_join(join_failed(
                CodeSignInFailure::NeedsNewerApp,
                wording::CODE_NEEDS_NEWER_APP.into(),
                None,
                None,
            ));
            back
        });
        self.point_back(back);
    }

    fn point_back(&self, server_url: Option<String>) {
        if let (Some(url), Some(services)) = (server_url, self.services()) {
            services.backend.set_server_url(url);
        }
    }

    fn accept_code(&self, code: LinkCode, from_outside: bool) {
        let pending = Pending {
            server_url: code.server_url,
            presented: Presented::Secret(code.secret),
        };
        let insecure = pending.server_url.starts_with("http://");
        if !from_outside && !insecure {
            self.start_code_sign_in(pending);
            return;
        }
        let server = server_name(&pending.server_url);
        let back = self.write(|state, _| {
            state.next_join();
            // A question replaces an attempt that may have moved the server.
            let back = state.return_to_server();
            state.device_link.join.pending = Some(pending);
            state.set_join(CodeSignInView {
                title: wording::sign_in_to(&server),
                body: if from_outside {
                    format!(
                        "{} {}",
                        wording::CODE_FROM_OUTSIDE,
                        wording::CODE_WHOSE_ACCOUNT
                    )
                } else {
                    wording::CODE_PLAIN_HTTP.into()
                },
                alert: None,
                step: CodeSignInStep::Confirm {
                    server,
                    insecure,
                    from_outside,
                },
            });
            back
        });
        self.point_back(back);
    }

    /// "Sign in" (from outside) and "Continue" (plain `http`).
    pub fn continue_code_sign_in(&self) {
        let pending = self.read(|state| state.device_link.join.pending.clone());
        if let Some(pending) = pending
            && matches!(self.code_sign_in().step, CodeSignInStep::Confirm { .. })
        {
            self.start_code_sign_in(pending);
        }
    }

    fn start_code_sign_in(&self, pending: Pending) {
        // A browser sign-in still waiting gives way, as does a restore.
        self.cancel_browser_sign_in();
        self.cancel_restore();
        self.write(|state, _| {
            state.sign_out_reason = None;
            // An attempt replacing another keeps what was there before the first.
            let before = state
                .device_link
                .join
                .before
                .take()
                .unwrap_or_else(|| Before {
                    server_url: state.auth.server_url.clone(),
                    server_info: state.auth.server_info.clone(),
                });
            // Before the attempt's number: a change of server ends the one before.
            state.use_server(&pending.server_url);
            let number = state.next_join();
            state.device_link.join.before = Some(before);
            let server = server_name(&pending.server_url);
            state.device_link.join.server = Some(server.clone());
            state.set_join(CodeSignInView {
                title: wording::connecting_to(&server),
                body: String::new(),
                alert: None,
                step: CodeSignInStep::Connecting { server },
            });
            state.device_link.join.pending = Some(pending);
            state.push_effect(Effect::CodeSignIn(number));
        });
    }

    /// Cancel, Back, "Scan again", "Use a password", and clearing "Signed in as". While signing
    /// in, the login is abandoned.
    pub fn cancel_code_sign_in(&self) {
        let end = |state: &mut State| {
            state.next_join();
            let back = state.return_to_server();
            state.set_join(CodeSignInView::default());
            back
        };
        let back = if self.read(State::code_sign_in_redeeming) {
            self.supersede_sign_in(|state| {
                let back = end(state);
                state.take_over_sign_in();
                Some(back)
            })
            .flatten()
        } else {
            self.write(|state, _| end(state))
        };
        self.point_back(back);
    }

    /// Ends the attempt with a failure, if it is still the current one.
    fn fail_code_sign_in(&self, number: u64, failure: CodeSignInFailure, message: &str) {
        self.fail_code_sign_in_saying(number, failure, message, None);
    }

    fn fail_code_sign_in_saying(
        &self,
        number: u64,
        failure: CodeSignInFailure,
        title: &str,
        detail: Option<&str>,
    ) {
        let back = self.write(|state, _| {
            if state.device_link.join.number != number {
                return None;
            }
            state.device_link.join.pending = None;
            let server = state.device_link.join.server.clone();
            let back = state.return_to_server();
            state.set_join(join_failed(failure, title.to_owned(), detail, server));
            back
        });
        self.point_back(back);
    }

    /// The end a refused request leads to; `false` when it is worth trying again. A limit ends
    /// only the claim: before and after it, the attempt waits and asks again.
    fn code_request_failed(
        &self,
        number: u64,
        error: &BackendError,
        server: &str,
        claiming: bool,
    ) -> bool {
        use CodeSignInFailure as F;
        let (failure, message) = match (error.status, error.code.as_str().as_ref()) {
            (_, "DEVICE_LINK_USED") => (F::AlreadyUsed, wording::CODE_USED.to_owned()),
            (_, "DEVICE_LINK_EXPIRED") => (F::Expired, wording::CODE_EXPIRED.to_owned()),
            (_, "DEVICE_LINK_OFF") => (F::Off, wording::CODE_OFF.to_owned()),
            (429, _) if claiming => (F::TooManyTries, wording::TOO_MANY_TRIES.to_owned()),
            _ if transient(error) => return false,
            _ => (F::Unusable, wording::cant_reach(server)),
        };
        self.fail_code_sign_in(number, failure, &message);
        true
    }

    /// Waits for `request` unless the attempt ends first, which drops it.
    async fn unless_cancelled<T>(
        &self,
        cancel: &Notify,
        request: impl Future<Output = T>,
    ) -> Option<T> {
        tokio::select! {
            biased;
            () = cancel.notified() => None,
            answer = request => Some(answer),
        }
    }

    /// `Effect::CodeSignIn`: connects, claims the code, waits for the answer and signs in.
    pub(crate) async fn run_code_sign_in(&self, number: u64) {
        let Some(services) = self.services().cloned() else {
            return;
        };
        let Some((pending, cancel, wake, deadline_ms)) = self.write(|state, now| {
            let join = &mut state.device_link.join;
            if join.number != number {
                return None;
            }
            let pending = join.pending.take()?;
            Some((
                pending,
                join.cancel.clone(),
                join.wake.clone(),
                now + CONNECT_MS,
            ))
        }) else {
            return;
        };
        let server = server_name(&pending.server_url);
        let Some((code, verifier, deadline_ms, keys)) = self
            .claim_code(&services, number, &pending, &cancel, deadline_ms)
            .await
        else {
            return;
        };
        drop(pending);
        if !self
            .wait_for_approval(
                &services,
                number,
                &code,
                &verifier,
                &cancel,
                &wake,
                deadline_ms,
            )
            .await
        {
            return;
        }
        self.redeem_code(number, code, verifier, server, keys).await;
    }

    async fn claim_code(
        &self,
        services: &Services,
        number: u64,
        pending: &Pending,
        cancel: &Notify,
        deadline_ms: u64,
    ) -> Option<(Secret, Secret, u64, Option<Pair>)> {
        let server = server_name(&pending.server_url);
        let Ok(verifier) = pkce::random_token() else {
            self.fail_code_sign_in(
                number,
                CodeSignInFailure::DidNotFinish,
                wording::CODE_DID_NOT_FINISH,
            );
            return None;
        };
        let mut failures = 0;
        // Nothing is presented before the server says it offers this.
        let mut offered = false;
        // Encrypted chats' keys, made before there is a session, where the server passes on
        // the note about them. Dropped with the attempt.
        let mut keys = None;
        loop {
            let error = if offered {
                let note = keys.as_ref().map(scan::note_of);
                let body = claim_body(&pending.presented, pkce::challenge(&verifier), note);
                let Some(body) = body else {
                    self.fail_code_sign_in(
                        number,
                        CodeSignInFailure::Expired,
                        wording::CODE_EXPIRED,
                    );
                    return None;
                };
                let claim = services.backend.device_link_controller_claim(body);
                match self.unless_cancelled(cancel, claim).await? {
                    Ok(claim) => {
                        return self.write(|state, now| {
                            if state.device_link.join.number != number {
                                return None;
                            }
                            let server = server.clone();
                            state.set_join(CodeSignInView {
                                title: wording::CODE_APPROVE_TITLE.into(),
                                body: wording::CODE_SAME_DIGITS.into(),
                                alert: None,
                                step: CodeSignInStep::Waiting {
                                    server,
                                    digits: Private::new(wording::code_digits(&claim.digits)),
                                },
                            });
                            let deadline_ms =
                                now + seconds_ms(claim.expires_in_seconds) + APPROVED_GRACE_MS;
                            Some((Secret::from(claim.code), verifier, deadline_ms, keys.take()))
                        });
                    }
                    Err(error) => error,
                }
            } else {
                // Points the backend at the code's server, and reads what it offers.
                let probe = self.probe(pending.server_url.clone(), false);
                match self.unless_cancelled(cancel, probe).await? {
                    Ok(Ok(info)) if info.device_link_sign_in => {
                        offered = true;
                        if self.read(|state| state.device_link.join.notes_at == Some(info.url)) {
                            keys = Pair::random().ok();
                        }
                        continue;
                    }
                    Ok(Ok(_)) => {
                        self.fail_code_sign_in(number, CodeSignInFailure::Off, wording::CODE_OFF);
                        return None;
                    }
                    Ok(Err(error)) => match too_old_name(&error) {
                        Some(name) => {
                            let name = (!name.is_empty()).then_some(name);
                            self.fail_code_sign_in(
                                number,
                                CodeSignInFailure::ServerTooOld,
                                &server_too_old_text(&pending.server_url, name),
                            );
                            return None;
                        }
                        // No server, or none that can be trusted: said as the connect screen
                        // says it.
                        None => match probe_failure(pending.server_url.clone(), &error) {
                            ProbeOutcome::TlsRefused { .. } => {
                                self.fail_code_sign_in_saying(
                                    number,
                                    CodeSignInFailure::Unusable,
                                    wording::TLS_TITLE,
                                    Some(&wording::tls_body("device")),
                                );
                                return None;
                            }
                            ProbeOutcome::NotSemaphore => {
                                self.fail_code_sign_in_saying(
                                    number,
                                    CodeSignInFailure::Unusable,
                                    wording::NOT_SEMAPHORE_TITLE,
                                    Some(wording::NOT_SEMAPHORE_BODY),
                                );
                                return None;
                            }
                            _ => error,
                        },
                    },
                    Err(error) => {
                        self.fail_code_sign_in(
                            number,
                            CodeSignInFailure::Unusable,
                            &error.to_string(),
                        );
                        return None;
                    }
                }
            };
            if self.code_request_failed(number, &error, &server, offered) {
                return None;
            }
            failures += 1;
            if self.now_ms() >= deadline_ms {
                self.fail_code_sign_in(number, CodeSignInFailure::Expired, wording::CODE_EXPIRED);
                return None;
            }
            self.set_join_alert(number, Some(wording::cant_reach_retrying(&server)));
            let wait = backoff(failures, error.retry_after_ms);
            let wait = Duration::from_millis(within(wait, self.now_ms(), deadline_ms));
            self.unless_cancelled(cancel, tokio::time::sleep(wait))
                .await?;
        }
    }

    fn set_join_alert(&self, number: u64, alert: Option<String>) {
        self.write(|state, _| {
            if state.device_link.join.number == number {
                let view = CodeSignInView {
                    alert,
                    ..state.device_link.join.view.clone()
                };
                state.set_join(view);
            }
        });
    }

    /// Whether the other device approved.
    #[allow(clippy::too_many_arguments)]
    async fn wait_for_approval(
        &self,
        services: &Services,
        number: u64,
        code: &Secret,
        verifier: &Secret,
        cancel: &Notify,
        wake: &Notify,
        deadline_ms: u64,
    ) -> bool {
        let Some(server) = self.read(|state| match &state.device_link.join.view.step {
            CodeSignInStep::Waiting { server, .. } => Some(server.clone()),
            _ => None,
        }) else {
            return false;
        };
        let mut delay = POLL_MS;
        let mut failures = 0;
        loop {
            let wait = tokio::time::timeout(Duration::from_millis(delay), wake.notified());
            if self.unless_cancelled(cancel, wait).await.is_none() {
                return false;
            }
            loop {
                let next = self.read(|state| {
                    if state.device_link.join.number != number {
                        Watch::Over
                    } else if state.device_link.join.shown {
                        Watch::Ask
                    } else {
                        Watch::Hidden
                    }
                });
                match next {
                    Watch::Over => return false,
                    Watch::Hidden => {
                        if self
                            .unless_cancelled(cancel, wake.notified())
                            .await
                            .is_none()
                        {
                            return false;
                        }
                    }
                    Watch::Ask => break,
                }
            }
            let body = wire::PollDeviceLinkRequestDto {
                code: code.expose().to_owned(),
                code_verifier: verifier.expose().to_owned(),
            };
            let poll = services.backend.device_link_controller_poll(body);
            let Some(answer) = self.unless_cancelled(cancel, poll).await else {
                return false;
            };
            match answer {
                Ok(answer) => {
                    failures = 0;
                    delay = POLL_MS;
                    self.set_join_alert(number, None);
                    match answer.status {
                        DeviceLinkPollStatus::Approved => return true,
                        DeviceLinkPollStatus::Refused => {
                            self.fail_code_sign_in(
                                number,
                                CodeSignInFailure::Refused,
                                wording::CODE_REFUSED,
                            );
                            return false;
                        }
                        DeviceLinkPollStatus::Expired => {
                            self.fail_code_sign_in(
                                number,
                                CodeSignInFailure::Expired,
                                wording::CODE_EXPIRED,
                            );
                            return false;
                        }
                        // Waiting, or a state from a newer server.
                        _ => {}
                    }
                }
                Err(error) => {
                    if self.code_request_failed(number, &error, &server, false) {
                        return false;
                    }
                    failures += 1;
                    let wait = backoff(failures, error.retry_after_ms);
                    delay = within(wait, self.now_ms(), deadline_ms);
                    if self.now_ms() >= deadline_ms {
                        self.fail_code_sign_in(
                            number,
                            CodeSignInFailure::Expired,
                            wording::CODE_EXPIRED,
                        );
                        return false;
                    }
                    self.set_join_alert(number, Some(wording::cant_reach_retrying(&server)));
                }
            }
        }
    }

    /// The last step, as sign in with browser's: the code and verifier for a session.
    async fn redeem_code(
        &self,
        number: u64,
        code: Secret,
        verifier: Secret,
        server: String,
        keys: Option<Pair>,
    ) {
        let Some(services) = self.services().cloned() else {
            return;
        };
        let Some((attempt, server_url)) = self.supersede_sign_in(|state| {
            if state.device_link.join.number != number
                || matches!(state.session, SessionState::SignedIn { .. })
            {
                return None;
            }
            let server_url = state.auth.server_url.clone()?;
            state.sign_out_reason = None;
            let attempt = state.take_over_sign_in();
            state.sign_in_is_new = true;
            state.set_join(CodeSignInView {
                title: wording::connecting_to(&server),
                body: String::new(),
                alert: None,
                step: CodeSignInStep::SigningIn {
                    server: server.clone(),
                },
            });
            Some((attempt, server_url))
        }) else {
            return;
        };
        let body = match (code.expose().parse(), verifier.expose().parse()) {
            (Ok(code), Ok(code_verifier)) => wire::DesktopLoginTokenRequestDto {
                code,
                code_verifier,
            },
            _ => {
                self.fail_code_sign_in(
                    number,
                    CodeSignInFailure::DidNotFinish,
                    wording::CODE_DID_NOT_FINISH,
                );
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
            Ok::<_, BackendError>((login, profile))
        }
        .await;
        let still = self.read(|state| {
            state.device_link.join.number == number
                && state.sign_in_attempt == attempt
                && state.auth.server_url.as_deref() == Some(server_url.as_str())
        });
        match redeemed {
            Ok((login, profile)) if still => {
                let name =
                    wording::account_name(&profile.username, profile.display_name.as_deref());
                self.write(|state, _| state.reading.server_url = Some(server_url.clone()));
                // Handed over before the engine can see the sign-in and make other keys.
                if let (Some(pair), Some(session)) = (keys, services.backend.e2ee_session()) {
                    let who = Account::new(&session.address, &session.user);
                    self.read(|state| state.e2ee.hand_keys(Made { who, pair, attempt }));
                }
                if self.signed_in(&services, &login.access_token, profile, attempt) {
                    self.write(|state, _| {
                        if state.device_link.join.number == number {
                            state.set_join(CodeSignInView {
                                title: wording::signed_in_as(&name),
                                body: String::new(),
                                alert: None,
                                step: CodeSignInStep::SignedIn,
                            });
                        }
                    });
                } else {
                    self.read(|state| state.e2ee.drop_keys(attempt));
                }
            }
            // Cancelled or replaced: core keeps nothing of it.
            _ if !still => {
                // Still this attempt when only the server moved under it.
                self.abandon_if_current(attempt);
                self.write(|state, _| {
                    if state.device_link.join.number == number {
                        state.set_join(CodeSignInView::default());
                    }
                });
            }
            _ => {
                if logged_in {
                    self.abandon_if_current(attempt);
                }
                self.fail_code_sign_in(
                    number,
                    CodeSignInFailure::DidNotFinish,
                    wording::CODE_DID_NOT_FINISH,
                );
            }
        }
    }
}

fn claim_body(
    presented: &Presented,
    challenge: String,
    note: Option<String>,
) -> Option<wire::ClaimDeviceLinkRequestDto> {
    let (secret, user_code) = match presented {
        Presented::Secret(secret) => (Some(secret.expose().parse().ok()?), None),
        Presented::Letters(letters) => (None, Some(letters.expose().parse().ok()?)),
    };
    Some(wire::ClaimDeviceLinkRequestDto {
        code_challenge: challenge,
        code_challenge_method: None,
        device_note: note.and_then(|note| note.parse().ok()),
        secret,
        user_code,
    })
}

impl State {
    /// What a status answer does to the dialog. The steps only move forward: an answer made
    /// before the approve button doesn't bring the question back. Once approved, only the server
    /// ends the watch: a passed expiry says nothing about whether the device got in.
    fn show_code_status(
        &mut self,
        status: Result<wire::DeviceLinkResponseDto, BackendError>,
        now: u64,
    ) {
        let view = self.device_link.show.view.clone();
        let approved = self.device_link.show.approval_sent;
        let kind = self.device_link.show.kind;
        match status {
            Err(error) if error.code.as_str() == "DEVICE_LINK_EXPIRED" => {
                self.finish_show(if approved {
                    could_not_tell(kind)
                } else {
                    expired()
                });
            }
            Err(error) if error.code.as_str() == "DEVICE_LINK_OFF" => {
                self.finish_show(switched_off());
            }
            Err(error) => {
                let over = now >= self.device_link.show.expires_at_ms;
                if over && !approved {
                    self.finish_show(expired());
                } else if transient(&error) {
                    self.set_show(ShowCodeView {
                        alert: Some(wording::SHOW_CODE_OFFLINE.to_owned()),
                        ..view
                    });
                } else if over {
                    self.finish_show(could_not_tell(kind));
                }
            }
            Ok(answer) => {
                self.device_link.show.expires_at_ms = now + seconds_ms(answer.expires_in_seconds);
                if let Some(device) = &answer.device {
                    self.device_link.show.kind = device_kind(&device.client_type);
                }
                let kind = self.device_link.show.kind;
                let name = answer.device.map(|device| device.name).unwrap_or_default();
                let digits = Private::new(wording::code_digits(
                    answer.digits.as_deref().unwrap_or_default(),
                ));
                // A successful answer ends "trying again".
                let view = if view.alert.as_deref() == Some(wording::SHOW_CODE_OFFLINE) {
                    ShowCodeView {
                        alert: None,
                        ..view
                    }
                } else {
                    view
                };
                match answer.status {
                    DeviceLinkStatus::Done => self.finish_show(done(kind, &name)),
                    DeviceLinkStatus::Approved => {
                        self.device_link.show.approval_sent = true;
                        self.set_show(ShowCodeView {
                            title: kind.confirm_title(),
                            body: confirm_body(kind, &name, &digits),
                            alert: None,
                            step: ShowCodeStep::Approving {
                                approve: kind.approve(),
                                device_name: name,
                                digits,
                            },
                        });
                    }
                    DeviceLinkStatus::Scanned
                        if matches!(view.step, ShowCodeStep::Waiting { .. }) =>
                    {
                        let note = answer.device_note.as_deref();
                        let note = note.and_then(|text| DeviceNote::from_text(text).ok());
                        self.device_link.show.older_offered = note.is_some() && self.e2ee.listed();
                        self.device_link.show.note = note;
                        self.set_show(ShowCodeView {
                            title: kind.confirm_title(),
                            body: confirm_body(kind, &name, &digits),
                            alert: None,
                            step: ShowCodeStep::Scanned {
                                approve: kind.approve(),
                                device_name: name,
                                digits,
                            },
                        });
                    }
                    _ => self.set_show(view),
                }
            }
        }
    }
}
