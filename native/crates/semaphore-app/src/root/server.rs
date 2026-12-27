//! Changing the address of the only server, from the sign-in screen, and renaming it. With
//! several, or from Settings, servers are added and removed instead (`manage`).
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
use semaphore_core::model::{ProbeOutcome, ServerInfo};
use semaphore_ui::auth::{AuthScreen, AuthStep, clean_server_name, probe_problem_text};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Idle,
    Testing,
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

    /// The person gave up.
    pub(super) fn cancel(&mut self) {
        self.phase = Phase::Idle;
        self.attempt += 1;
    }

    /// The test came back. `false`: it was cancelled meanwhile.
    pub(super) fn end(&mut self, attempt: u64) -> bool {
        if attempt != self.attempt || self.phase != Phase::Testing {
            return false;
        }
        self.phase = Phase::Idle;
        true
    }
}

/// What the app keeps about changing server.
#[derive(Default)]
pub(super) struct ServerChange {
    /// The connect step's test.
    connect: Switch,
    /// The name typed for the server being signed in to, until `remember_server` saves it.
    named: Option<String>,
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

    /// Whether the server on screen's address can still be changed: the only one there is, on the
    /// stack core can move. Otherwise it is removed and another added.
    pub(super) fn can_change_server(&self, cx: &App) -> bool {
        !self.has_several() && self.services(cx).is_some_and(|services| services.movable)
    }

    /// "Change server" where the address can't change: asks about removing this one instead.
    pub(super) fn refuse_change_server(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.can_change_server(cx) {
            return false;
        }
        let id = self.server_id(cx);
        self.open_remove_server(&id, window, cx);
        true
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

    // ---- The connect step of the sign-in screen. ----

    /// The sign-in screen's "Change server": the connect step, with the address of the server in
    /// use filled in and "Cancel" back to it. Nothing about that server changes here.
    pub(super) fn open_connect_step(
        &mut self,
        auth: &Entity<AuthScreen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_change_server(window, cx) {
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
