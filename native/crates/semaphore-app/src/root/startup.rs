//! Start-up: resuming the session stored at the last run, trying again by itself while the server
//! doesn't answer, saying so when the password store doesn't work, and what a sign-in ending does
//! to the sign-in screen.
//!
//! **Retrying.** One attempt at a time. The timer, the OS coming back (network or wake, debounced)
//! and the "Try again" button all go through [`AppRoot::retry_restore`], which does nothing while
//! an attempt runs. A server that answers 401/403 ends it: the refusal's reason is shown. "Sign in
//! again" and Change server cancel it first, so a late result writes nothing (core's attempt
//! number) and no timer is left running.

use super::{AppRoot, Restore, server_label};
use gpui_kit::*;
use semaphore_core::CoreError;
use semaphore_core::auth_forms::retry_delay;
use semaphore_core::backend::SessionStorage;
use semaphore_core::model::{ProbeOutcome, RestoreOutcome, SessionState};
use semaphore_platform_desktop::lifecycle::OsEvent;
use semaphore_ui::auth::{AuthScreen, restore_server_too_old, restore_unreachable};
use semaphore_ui::kit::ToastRequest;
use std::time::Duration;

/// How long network and wake events are gathered before one attempt: a laptop coming back sends
/// several in a row.
pub(super) const NETWORK_DEBOUNCE: Duration = Duration::from_millis(750);

/// The toast for a password store that can't keep the session: said once per run.
pub(super) const PASSWORD_STORE_TOAST: &str = "password-store";

/// What starts an attempt when a timer or an event says so.
pub(super) type Start<V> = fn(&mut V, &mut Window, &mut Context<V>);

/// When to try restoring the session again, and whether an attempt is running.
#[derive(Default)]
pub(super) struct RestoreRetry {
    /// Moves with each attempt and each cancel: a result with an old number is stale.
    attempt: u64,
    /// Attempts that found the server unreachable, since the last one that didn't.
    failures: u32,
    timer: Option<Task<()>>,
    /// Network and wake events, gathered for [`NETWORK_DEBOUNCE`].
    gathering: Option<Task<()>>,
    running: bool,
}

impl RestoreRetry {
    /// An attempt is starting. `None` while one runs: that one is the attempt. Drops the timers,
    /// whatever started this one.
    pub(super) fn begin(&mut self) -> Option<u64> {
        if self.running {
            return None;
        }
        self.timer = None;
        self.gathering = None;
        self.running = true;
        self.attempt += 1;
        Some(self.attempt)
    }

    pub(super) fn running(&self) -> bool {
        self.running
    }

    /// An attempt came back. `false`: it was cancelled or replaced since, and its result is
    /// dropped.
    pub(super) fn finish(&mut self, attempt: u64) -> bool {
        if attempt != self.attempt {
            return false;
        }
        self.running = false;
        true
    }

    /// The attempt found the server unreachable: wait, then `start`. The wait grows with each
    /// failure and is never less than the server asked for.
    pub(super) fn failed<V: 'static>(
        &mut self,
        retry_after_ms: Option<u64>,
        window: &Window,
        cx: &mut Context<V>,
        start: Start<V>,
    ) {
        self.failures = self.failures.saturating_add(1);
        let delay = retry_delay(self.failures, retry_after_ms);
        self.timer = Some(wait_then(delay, window, cx, start));
    }

    /// The attempt ended some other way (signed in, refused, nothing stored): nothing to retry.
    pub(super) fn settled(&mut self) {
        self.failures = 0;
        self.timer = None;
        self.gathering = None;
    }

    /// Stops it all: the running attempt's result is stale from here on, and no timer is left.
    pub(super) fn cancel(&mut self) {
        self.attempt += 1;
        self.running = false;
        self.settled();
    }

    /// The OS came back (network available, or woke): one attempt after [`NETWORK_DEBOUNCE`], however
    /// many events arrive meanwhile. Other events are not for this.
    pub(super) fn os_event<V: 'static>(
        &mut self,
        event: OsEvent,
        window: &Window,
        cx: &mut Context<V>,
        start: Start<V>,
    ) {
        use semaphore_core::NetworkState;
        if !matches!(
            event,
            OsEvent::Resumed | OsEvent::Network(NetworkState::Available)
        ) {
            return;
        }
        self.gathering = Some(wait_then(NETWORK_DEBOUNCE, window, cx, start));
    }
}

fn wait_then<V: 'static>(
    delay: Duration,
    window: &Window,
    cx: &mut Context<V>,
    start: Start<V>,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(delay).await;
        this.update_in(cx, start).ok();
    })
}

/// A sign-in ended, however it ended: the screen sends again under the number it started under.
/// `reconcile` skips a session that is unchanged, so a second identical failure would otherwise
/// leave the spinner on.
pub(super) fn sign_in_ended<C: AppContext>(
    auth: &WeakEntity<AuthScreen>,
    number: u64,
    result: &Result<(), CoreError>,
    cx: &mut C,
) {
    if let Err(error) = result {
        log::warn!("signing in: {error}");
    }
    auth.update(cx, |auth, cx| auth.clear_busy(number, cx)).ok();
}

/// What start-up keeps on the root.
#[derive(Default)]
pub(super) struct Startup {
    pub(super) retry: RestoreRetry,
    /// The password-store toast has been shown in this run.
    store_warned: bool,
    /// "Change server" on the too-old screen: the sign-in screen opens on its connect step.
    pub(super) open_connect: bool,
    /// OS events for the retry, from the watcher's thread.
    os_events: Option<async_channel::Sender<OsEvent>>,
}

impl Startup {
    pub(super) fn os_events(&self) -> Option<async_channel::Sender<OsEvent>> {
        self.os_events.clone()
    }
}

impl AppRoot {
    /// Resumes the stored session. The splash stays up meanwhile, or, on the retry screen, stays
    /// that screen. Nothing while an attempt is already running.
    pub(super) fn restore_session(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(services) = self.services(cx) else {
            return;
        };
        let Some(attempt) = self.startup.retry.begin() else {
            return;
        };
        if !matches!(
            self.restore,
            Restore::Unreachable { .. } | Restore::TooOld { .. }
        ) {
            self.restore = Restore::Running;
        }
        let core = services.core.clone();
        let asked = url.clone();
        let ticket = core.restore_ticket();
        self.run_for_server(
            &services.exec,
            window,
            cx,
            async move { core.restore_session_with(asked, ticket).await },
            move |this, outcome, window, cx| this.restore_done(attempt, url, outcome, window, cx),
        );
        cx.notify();
    }

    fn restore_done(
        &mut self,
        attempt: u64,
        url: String,
        outcome: Result<RestoreOutcome, CoreError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.startup.retry.finish(attempt) {
            // Cancelled ("Sign in again", Change server): nothing of it applies.
            return;
        }
        self.restore = match outcome {
            Ok(RestoreOutcome::Unreachable { error }) => {
                self.startup
                    .retry
                    .failed(error.retry_after_ms, window, cx, Self::retry_restore);
                Restore::Unreachable { url, error }
            }
            Ok(RestoreOutcome::TooOld { url, name }) => {
                // Only "Try again" or the OS coming back asks again: an update takes a while.
                self.startup.retry.settled();
                Restore::TooOld { url, name }
            }
            Ok(outcome) => {
                log::info!("restoring the session: {outcome:?}");
                self.startup.retry.settled();
                Restore::Idle
            }
            Err(error) => {
                log::warn!("restoring the session: {error}");
                self.startup.retry.settled();
                Restore::Idle
            }
        };
        // Whatever the session is now, the screens follow it again.
        self.shown = None;
        cx.notify();
    }

    /// Tries to resume the session again, from the timer, the OS or "Try again". Only from the
    /// retry screen, and not while an attempt runs.
    pub(super) fn retry_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Restore::Unreachable { url, .. } | Restore::TooOld { url, .. }) = &self.restore else {
            return;
        };
        let url = url.clone();
        self.restore_session(url, window, cx);
    }

    /// "Sign in again" and Change server: the stored session stays stored, nothing waits.
    pub(super) fn cancel_restore(&mut self, cx: &mut Context<Self>) {
        self.startup.retry.cancel();
        if let Some(core) = self.core(cx) {
            core.cancel_restore();
        }
        if self.restore != Restore::Idle {
            self.restore = Restore::Idle;
            self.shown = None;
            cx.notify();
        }
    }

    /// Hands the OS events to the retry, on the UI thread. Called once, at start.
    pub(super) fn forward_os_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (sender, events) = async_channel::unbounded();
        self.startup.os_events = Some(sender);
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let gone = this
                    .update_in(cx, |this, window, cx| {
                        this.startup
                            .retry
                            .os_event(event, window, cx, Self::retry_restore)
                    })
                    .is_err();
                if gone {
                    return;
                }
            }
        })
        .detach();
    }

    /// What the OS said, for the retry as well as core.
    pub(super) fn retry_on_os_event(&self, event: OsEvent) {
        if let Some(events) = self.startup.os_events() {
            events.try_send(event).ok();
        }
    }

    /// The retry screen: where the stored session can't be checked.
    pub(super) fn restore_screen(
        &self,
        url: &str,
        error: &semaphore_core::model::ErrorView,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let sign_in_again = cx.entity().downgrade();
        let try_again = sign_in_again.clone();
        restore_unreachable(
            &server_label(url),
            error,
            self.startup.retry.running(),
            move |_, cx| {
                sign_in_again
                    .update(cx, |this, cx| this.cancel_restore(cx))
                    .ok();
            },
            move |window, cx| {
                try_again
                    .update(cx, |this, cx| this.retry_restore(window, cx))
                    .ok();
            },
            cx,
        )
    }

    /// "Cancel" on the connect step over a server known to be too old: back to the screen that
    /// says so, never to a sign-in form. Whether it was one.
    pub(super) fn back_to_too_old(
        &mut self,
        auth: &Entity<AuthScreen>,
        url: &str,
        server_name: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(ProbeOutcome::TooOld { url, name }) =
            self.core(cx).and_then(|core| core.known_too_old(url))
        else {
            return false;
        };
        // What "Try again" shows if there is no stored session to resume.
        let step = self.sign_in_step(url.clone(), server_name, None, cx);
        auth.update(cx, |auth, cx| {
            auth.set_server_cancel(false, cx);
            auth.set_step(step, cx);
        });
        self.restore = Restore::TooOld { url, name };
        self.shown = None;
        cx.notify();
        true
    }

    /// The screen for a server older than this app works with.
    pub(super) fn too_old_screen(
        &self,
        url: &str,
        name: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let change_server = cx.entity().downgrade();
        let try_again = change_server.clone();
        restore_server_too_old(
            url,
            name,
            self.startup.retry.running(),
            !self.can_change_server(cx),
            move |window, cx| {
                change_server
                    .update(cx, |this, cx| {
                        if this.refuse_change_server(window, cx) {
                            return;
                        }
                        this.cancel_restore(cx);
                        this.startup.open_connect = true;
                    })
                    .ok();
            },
            move |window, cx| {
                try_again
                    .update(cx, |this, cx| this.retry_restore(window, cx))
                    .ok();
            },
            cx,
        )
    }

    /// Whether this computer's password store works, as the screens say it: on the sign-in screen
    /// when it failed to load the session, and as one toast per run when it failed to save it.
    pub(super) fn show_password_store(&mut self, session: &SessionState, cx: &mut Context<Self>) {
        let Some(core) = self.core(cx) else {
            return;
        };
        let unavailable = core.session_storage() == SessionStorage::Unavailable;
        match session {
            SessionState::SignedIn { .. } => {
                if unavailable && !self.startup.store_warned {
                    self.startup.store_warned = true;
                    let request = ToastRequest::new(semaphore_ui::auth::NO_PASSWORD_STORE)
                        .id(PASSWORD_STORE_TOAST);
                    self.toasts().show(request, cx);
                }
            }
            _ => {
                if let Some(auth) = self.auth.clone() {
                    auth.update(cx, |auth, cx| {
                        auth.set_password_store_unavailable(unavailable, cx)
                    });
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "startup_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "too_old_tests.rs"]
mod too_old_tests;
