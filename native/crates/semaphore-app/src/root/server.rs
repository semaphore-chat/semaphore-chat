//! Changing server, from Settings and from the sign-in screen.
//!
//! **Settings.** The "Change server" dialog (`semaphore_ui::settings::ChangeServerDialog`) tests
//! the address first, with `Core::test_server`, which touches nothing of the session. Only a
//! server that answered, and a person who has not cancelled since, goes on: the attempt number is
//! checked again right before signing out, which is the same `Core::sign_out` the account menu's
//! Log Out runs (it leaves a call and tells the old server), with no "you were signed out"
//! notice. Once that has finished, `Core::adopt_server` moves core to the new server, which it
//! refuses while a session is live. From the first sign-out step on, the dialog can't be
//! cancelled and shows as busy. The same address as the one in use saves the name and closes.
//!
//! **The sign-in screen.** "Change server" opens the connect step with the address filled in and
//! "Cancel" (when there is a server to go back to). It tests with `Core::test_server` and only
//! then adopts, so Cancel, a failed test and a late answer all leave the server in use as it was.
//!
//! **The name.** What the person typed for a server is kept in the settings with its address
//! (`Settings::server_name`) once they are signed in, and used for that address only.

use super::{AppRoot, server_label};
use crate::settings::SavedServerName;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::CoreError;
use semaphore_core::links::{ServerScheme, canonical_server_url, split_server_input};
use semaphore_core::model::{ProbeOutcome, ServerInfo};
use semaphore_ui::auth::{
    AuthScreen, AuthStep, SETUP_NEEDED_NOTICE, clean_server_name, probe_problem_text,
};
use semaphore_ui::settings::{ChangeServerDialog, ChangeServerEvent, ChangeServerPhase};

/// What the dialog says when the sign-out itself failed.
pub(super) const SIGN_OUT_FAILED: &str = "Couldn't sign out of the current server. Try again.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Idle,
    Testing,
    SigningOut,
}

/// One change of server in flight, and which attempt is the wanted one. Every answer that comes
/// back carries its attempt's number; one that finds another number here is dropped.
#[derive(Debug, Default)]
pub(super) struct Switch {
    attempt: u64,
    phase: Phase,
}

impl Switch {
    /// A test starts. `None` while one runs or the sign-out is under way.
    pub(super) fn begin(&mut self) -> Option<u64> {
        if self.phase != Phase::Idle {
            return None;
        }
        self.phase = Phase::Testing;
        self.attempt += 1;
        Some(self.attempt)
    }

    /// The person gave up. `false` once the sign-out has started: there is no way back from it.
    pub(super) fn cancel(&mut self) -> bool {
        if self.phase == Phase::SigningOut {
            return false;
        }
        self.phase = Phase::Idle;
        self.attempt += 1;
        true
    }

    /// The test came back without a server to go to (or, for the connect step, with the one to
    /// adopt right now). `false`: it was cancelled meanwhile.
    pub(super) fn end(&mut self, attempt: u64) -> bool {
        if attempt != self.attempt || self.phase != Phase::Testing {
            return false;
        }
        self.phase = Phase::Idle;
        true
    }

    /// The test found a server: checked once more, right before the first thing that changes the
    /// session, which is then under way and can't be cancelled.
    pub(super) fn commit(&mut self, attempt: u64) -> bool {
        if attempt != self.attempt || self.phase != Phase::Testing {
            return false;
        }
        self.phase = Phase::SigningOut;
        true
    }

    /// The change is over, one way or the other.
    pub(super) fn done(&mut self) {
        self.phase = Phase::Idle;
        self.attempt += 1;
    }

    #[cfg(test)]
    pub(super) fn signing_out(&self) -> bool {
        self.phase == Phase::SigningOut
    }
}

/// What typing an address in the dialog does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Plan {
    /// It is the server in use: only the name can change.
    SameServer,
    Test,
}

/// The origin core would use for `url`, whatever way it is spelled.
fn canonical(url: &str) -> Option<String> {
    canonical_server_url(&split_server_input(url, ServerScheme::Https)).ok()
}

pub(super) fn plan(current: Option<&str>, typed: &str) -> Plan {
    match (current.and_then(canonical), canonical(typed)) {
        (Some(current), Some(typed)) if current == typed => Plan::SameServer,
        _ => Plan::Test,
    }
}

/// What the test's answer means for the change.
#[derive(Debug, PartialEq)]
pub(super) enum Tested {
    /// Cancelled meanwhile: nothing of it applies.
    Dropped,
    /// Stay where we are and say why.
    Show(String),
    /// Sign out of the old server, then move to this one.
    SignOut(Box<ServerInfo>),
}

pub(super) fn after_test(
    switch: &mut Switch,
    attempt: u64,
    answer: Result<ProbeOutcome, CoreError>,
) -> Tested {
    let (message, info) = match answer {
        Ok(ProbeOutcome::Ok { info }) if info.needs_setup => {
            (Some(SETUP_NEEDED_NOTICE.to_owned()), Some(info))
        }
        Ok(ProbeOutcome::Ok { info }) => (None, Some(info)),
        Ok(other) => (probe_problem_text(&other), None),
        Err(error) => (Some(format!("Couldn't reach that server: {error}")), None),
    };
    match (message, info) {
        (None, Some(info)) => {
            if switch.commit(attempt) {
                Tested::SignOut(Box::new(info))
            } else {
                Tested::Dropped
            }
        }
        (message, _) => {
            if switch.end(attempt) {
                Tested::Show(message.unwrap_or_default())
            } else {
                Tested::Dropped
            }
        }
    }
}

/// What the end of the sign-out means for the change.
#[derive(Debug, PartialEq)]
pub(super) enum SignedOut {
    /// Signed out: move core to the new server.
    Adopt,
    /// Still signed in to the old server: say so, and adopt nothing.
    Show(&'static str),
}

pub(super) fn after_sign_out(switch: &mut Switch, result: &Result<(), CoreError>) -> SignedOut {
    switch.done();
    match result {
        Ok(()) => SignedOut::Adopt,
        Err(_) => SignedOut::Show(SIGN_OUT_FAILED),
    }
}

/// What the app keeps about changing server.
#[derive(Default)]
pub(super) struct ServerChange {
    /// The dialog's change.
    switch: Switch,
    /// The connect step's test.
    connect: Switch,
    dialog: Option<Entity<ChangeServerDialog>>,
    _subscription: Option<Subscription>,
    /// The name typed for the server being signed in to, until `remember_server` saves it.
    named: Option<String>,
}

impl ServerChange {
    pub(super) fn dialog(&self) -> Option<Entity<ChangeServerDialog>> {
        self.dialog.clone()
    }
}

impl AppRoot {
    /// What the sign-in screen and Settings call this server: the name saved for its address, else
    /// the host.
    pub(super) fn saved_server_label(&self, url: &str) -> String {
        self.settings
            .get()
            .name_for(url)
            .map_or_else(|| server_label(url), str::to_owned)
    }

    /// The name shown for a server just chosen: typed, else saved for this address, else the
    /// server's own, else its address.
    fn chosen_label(&self, info: &ServerInfo, typed: Option<&str>) -> String {
        typed
            .map(str::to_owned)
            .or_else(|| self.settings.get().name_for(&info.url).map(str::to_owned))
            .or_else(|| info.name.clone())
            .unwrap_or_else(|| info.url.clone())
    }

    /// After a sign-in: the name typed for this server goes into the settings, with its address.
    pub(super) fn remember_server_name(&mut self, url: &str, cx: &mut Context<Self>) {
        let Some(name) = self
            .server_change
            .named
            .take()
            .and_then(|n| clean_server_name(&n))
        else {
            return;
        };
        let saved = SavedServerName {
            url: url.to_owned(),
            name,
        };
        self.update_settings(cx, |settings| settings.server_name = Some(saved));
    }

    // ---- The dialog in Settings. ----

    /// Each server is pinned to its address: with several, "Change server" says so and does
    /// nothing, wherever it is pressed. Adding and removing them is its own screen.
    pub(super) fn refuse_change_server(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.has_several() {
            return false;
        }
        let message = "Changing a server's address isn't possible with several servers";
        self.toasts()
            .show(semaphore_ui::kit::ToastRequest::new(message), cx);
        true
    }

    /// "Change server" in Settings › Desktop app.
    pub(super) fn open_change_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.server_change.dialog.is_some() {
            return;
        }
        if self.refuse_change_server(cx) {
            return;
        }
        let Some(url) = self
            .services(cx)
            .and_then(|services| services.backend.server_url())
        else {
            return;
        };
        let label = self.saved_server_label(&url);
        let name = self.settings.get().name_for(&url).map(str::to_owned);
        let dialog = cx.new(|cx| ChangeServerDialog::new(label, &url, name.as_deref(), window, cx));
        self.server_change._subscription = Some(cx.subscribe_in(
            &dialog,
            window,
            |root, _, event: &ChangeServerEvent, window, cx| match event.clone() {
                ChangeServerEvent::Cancel => root.close_change_server(cx),
                ChangeServerEvent::Submit { url, name } => {
                    root.submit_change_server(url, name, window, cx)
                }
            },
        ));
        self.server_change.dialog = Some(dialog);
        cx.notify();
    }

    /// Closes the dialog, unless the sign-out is already under way. A test still running is
    /// dropped: its answer finds another attempt number.
    pub(super) fn close_change_server(&mut self, cx: &mut Context<Self>) {
        if self.server_change.dialog.is_some() && self.server_change.switch.cancel() {
            self.server_change.dialog = None;
            self.server_change._subscription = None;
            cx.notify();
        }
    }

    fn submit_change_server(
        &mut self,
        url: String,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(services) = self.services(cx) else {
            return;
        };
        let current = services.backend.server_url();
        if plan(current.as_deref(), &url) == Plan::SameServer {
            if let Some(current) = current {
                self.rename_server(current, name, cx);
            }
            self.close_change_server(cx);
            return;
        }
        let Some(attempt) = self.server_change.switch.begin() else {
            return;
        };
        if let Some(dialog) = &self.server_change.dialog {
            dialog.update(cx, |dialog, cx| {
                dialog.set_phase(ChangeServerPhase::Testing, cx)
            });
        }
        let (core, exec) = (services.core.clone(), services.exec.clone());
        self.run_for_server(
            &exec,
            window,
            cx,
            async move { core.test_server(url).await },
            move |this, answer, window, cx| {
                this.change_server_tested(attempt, name, answer, window, cx)
            },
        );
    }

    /// The server in use keeps its address and gets this name, or none.
    pub(super) fn rename_server(
        &mut self,
        url: String,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let saved = name.clone().map(|name| SavedServerName {
            url: url.clone(),
            name,
        });
        self.update_settings(cx, |settings| settings.server_name = saved);
        // Core's, not `self.server_info`: a restored start has probed, the sign-in screen hasn't.
        let own = self
            .core(cx)
            .and_then(|core| core.server_info())
            .filter(|info| info.url == url)
            .and_then(|info| info.name);
        let name = name.or(own);
        if let Some(services) = self.services(cx) {
            let (data_dir, url, name) = (services.data_dir.clone(), url.clone(), name.clone());
            self.list_job(
                move || {
                    semaphore_core::servers::rename(&data_dir, &url, name.as_deref());
                },
                cx,
            );
        }
        let shown = name.unwrap_or_else(|| server_label(&url));
        self.server = Some((url, shown));
        self.refresh_desktop_tab(cx);
    }

    fn change_server_tested(
        &mut self,
        attempt: u64,
        name: Option<String>,
        answer: Result<ProbeOutcome, CoreError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = self.server_change.dialog.clone();
        let info = match after_test(&mut self.server_change.switch, attempt, answer) {
            Tested::Dropped => return,
            Tested::Show(message) => {
                if let Some(dialog) = dialog {
                    dialog.update(cx, |dialog, cx| dialog.show_error(message, cx));
                }
                return;
            }
            Tested::SignOut(info) => *info,
        };
        let Some(services) = self.services(cx) else {
            return;
        };
        let (core, exec) = (services.core.clone(), services.exec.clone());
        // The sign-in screen that follows the sign-out is for the new server, whichever of the
        // two (the session ending, this) the screens notice first.
        let before = (self.server.clone(), self.server_info.clone());
        let label = self.chosen_label(&info, name.as_deref());
        self.server = Some((info.url.clone(), label));
        self.server_info = Some(info.clone());
        if let Some(dialog) = dialog {
            dialog.update(cx, |dialog, cx| {
                dialog.set_phase(ChangeServerPhase::SigningOut, cx)
            });
        }
        self.run_for_server(
            &exec,
            window,
            cx,
            async move { core.sign_out().await },
            move |this, result, _, cx| {
                this.change_server_signed_out(info, name, before, result, cx)
            },
        );
        cx.notify();
    }

    fn change_server_signed_out(
        &mut self,
        info: ServerInfo,
        name: Option<String>,
        before: (Option<(String, String)>, Option<ServerInfo>),
        result: Result<(), CoreError>,
        cx: &mut Context<Self>,
    ) {
        match after_sign_out(&mut self.server_change.switch, &result) {
            SignedOut::Adopt => {
                // Before the server changes, so the list's entry for the one left says so.
                if let (Some(services), Some((old, _))) = (self.services(cx), &before.0) {
                    let (data_dir, old) = (services.data_dir.clone(), old.clone());
                    self.list_job(
                        move || {
                            semaphore_core::servers::record_sign_out(&data_dir, &old);
                        },
                        cx,
                    );
                }
                if let Some(core) = self.core(cx) {
                    core.adopt_server(info);
                }
                // Not before: until the sign-out is over, what is saved belongs to the old server.
                self.server_change.named = name;
                self.server_change.dialog = None;
                self.server_change._subscription = None;
                self.shown = None;
            }
            SignedOut::Show(message) => {
                log::warn!("changing server, signing out: {}", result.err().unwrap());
                (self.server, self.server_info) = before;
                if let Some(dialog) = self.server_change.dialog.clone() {
                    dialog.update(cx, |dialog, cx| dialog.show_error(message.to_owned(), cx));
                }
            }
        }
        cx.notify();
    }

    // ---- The connect step of the sign-in screen. ----

    /// The sign-in screen's "Change server": the connect step, with the address of the server in
    /// use filled in and "Cancel" back to it. Nothing about that server changes here.
    pub(super) fn open_connect_step(
        &mut self,
        auth: &Entity<AuthScreen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_change_server(cx) {
            return;
        }
        // A sign-in still on its way would end on the server being left.
        self.cancel_restore(cx);
        let current = self.server.as_ref().map(|(url, _)| url.clone());
        auth.update(cx, |auth, cx| {
            auth.stop_waiting(cx);
            auth.set_step(
                AuthStep::ServerUrl {
                    testing: false,
                    error: None,
                },
                cx,
            );
            auth.set_server_cancel(current.is_some(), cx);
            if let Some(url) = &current {
                auth.set_server_url(url, window, cx);
            }
            auth.clear_server_name(window, cx);
        });
    }

    /// A session began: a test still running on the connect step has nothing to move any more.
    pub(super) fn drop_connect_test(&mut self) {
        self.server_change.connect.cancel();
    }

    /// "Cancel" on the connect step: back to the server in use, which was never changed. A test
    /// still running is dropped.
    pub(super) fn cancel_connect_step(
        &mut self,
        auth: &Entity<AuthScreen>,
        cx: &mut Context<Self>,
    ) {
        self.server_change.connect.cancel();
        let Some((url, name)) = self.server.clone() else {
            return;
        };
        if self.back_to_too_old(auth, &url, name.clone(), cx) {
            return;
        }
        let step = self.sign_in_step(url, name, None, cx);
        auth.update(cx, |auth, cx| {
            auth.set_server_cancel(false, cx);
            auth.set_step(step, cx);
        });
        self.refresh_sign_in_step(cx);
    }

    /// "Connect": test the address, and only a server that answered, and that the person has not
    /// cancelled since, becomes the one in use.
    pub(super) fn connect_server(
        &mut self,
        auth: &Entity<AuthScreen>,
        url: String,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An address another server already has opens that one.
        if self.has_several()
            && let Some(other) = self.open_server_at(&url, cx)
        {
            self.show_server(&other, window, cx);
            return;
        }
        let Some(services) = self.services(cx) else {
            return;
        };
        let Some(attempt) = self.server_change.connect.begin() else {
            return;
        };
        let (core, exec) = (services.core.clone(), services.exec.clone());
        auth.update(cx, |auth, cx| {
            auth.set_step(
                AuthStep::ServerUrl {
                    testing: true,
                    error: None,
                },
                cx,
            )
        });
        let auth = auth.downgrade();
        self.run_for_server(
            &exec,
            window,
            cx,
            async move { core.test_server(url).await },
            move |this, answer, _, cx| this.connect_tested(&auth, attempt, name, answer, cx),
        );
    }

    fn connect_tested(
        &mut self,
        auth: &WeakEntity<AuthScreen>,
        attempt: u64,
        name: Option<String>,
        answer: Result<ProbeOutcome, CoreError>,
        cx: &mut Context<Self>,
    ) {
        let step = match answer {
            Ok(ProbeOutcome::Ok { info }) => {
                if !self.server_change.connect.end(attempt) {
                    return;
                }
                // A restore still waiting is for the server being left.
                self.cancel_restore(cx);
                if let Some(core) = self.core(cx) {
                    core.adopt_server(info.clone());
                }
                let shown = self.chosen_label(&info, name.as_deref());
                self.server_change.named = name;
                // A code belongs to the server it was opened on: never tried on another.
                if self
                    .server
                    .as_ref()
                    .is_some_and(|(url, _)| *url != info.url)
                {
                    self.forget_kept_invite(cx);
                }
                self.server = Some((info.url.clone(), shown.clone()));
                self.server_info = Some(info.clone());
                let mode = info.registration;
                auth.update(cx, |auth, cx| {
                    auth.set_registration(mode, cx);
                    auth.set_server_cancel(false, cx);
                })
                .ok();
                self.sign_in_step(info.url, shown, None, cx)
            }
            other => {
                if !self.server_change.connect.end(attempt) {
                    return;
                }
                let error = match other {
                    Err(error) => format!("Couldn't reach that server: {error}"),
                    Ok(outcome) => probe_problem_text(&outcome).unwrap_or_default(),
                };
                AuthStep::ServerUrl {
                    testing: false,
                    error: Some(error),
                }
            }
        };
        auth.update(cx, |auth, cx| auth.set_step(step, cx)).ok();
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
pub(super) mod tests;
