//! Each server's encrypted chats on screen (`semaphore_ui::settings::E2eeScreens`): its view
//! from that server's core, its taps run against it, its notices as toasts. A dialog or a toast
//! names its server while there is more than one.

use super::AppRoot;
use super::server_root::{ServerEvent, ServerRoot};
use gpui_kit::*;
use semaphore_core::Core;
use semaphore_core::model::{E2eeAnswer, E2eeNotice, E2eeRecoveryMade, E2eeView};
use semaphore_ui::kit::ToastRequest;
use semaphore_ui::settings::{E2eeScreens, E2eeTap, E2eeUiEvent, MadeKey, Secret, SettingsTab};
use std::collections::HashSet;
use std::sync::Arc;

/// This session's encrypted chats for one server.
pub(super) struct ServerE2ee {
    pub(super) screens: Entity<E2eeScreens>,
    /// The server's name while there is more than one.
    name: Option<String>,
    /// The notices already toasted.
    told: HashSet<String>,
    /// The toasts shown, which go with the session.
    toasts: HashSet<String>,
    _subscription: Subscription,
}

async fn run(core: Arc<Core>, tap: E2eeTap) -> E2eeAnswer {
    match tap {
        E2eeTap::Yes {
            device,
            revision,
            older,
        } => core.e2ee_yes(device, revision, older).await,
        E2eeTap::No { device } => core.e2ee_no(device).await,
        E2eeTap::Close { device, revision } => core.e2ee_close_question(device, revision).await,
        E2eeTap::Ask { device } => core.e2ee_ask(device).await,
        E2eeTap::SendOlder { device } => core.e2ee_send_older(device).await,
        E2eeTap::NoToEach { devices } => {
            let mut first = E2eeAnswer::Taken;
            for device in devices {
                let answer = core.e2ee_no(device).await;
                if first == E2eeAnswer::Taken {
                    first = answer;
                }
            }
            first
        }
        E2eeTap::Recover { typed, remove } => core.e2ee_recover(typed.0, remove).await,
        E2eeTap::StartOver { password } => {
            core.e2ee_start_over(password.map(|password| password.0))
                .await
        }
        E2eeTap::ThatWasMe => core.e2ee_that_was_me().await,
        E2eeTap::UseServerDevices { doubt } => core.e2ee_use_server_devices(doubt).await,
        E2eeTap::SetUpAgain => core.e2ee_set_up_again().await,
        E2eeTap::OlderSeen => core.e2ee_older_seen().await,
        E2eeTap::RecoveryConfirm { draft, typed } => {
            core.e2ee_recovery_confirm(draft, typed.0).await
        }
        E2eeTap::RecoveryCancel { draft } => core.e2ee_recovery_cancel(draft),
        E2eeTap::RecoveryRemove { id } => core.e2ee_recovery_remove(id).await,
        E2eeTap::RecoveryLater => core.e2ee_recovery_later().await,
    }
}

async fn make_key(core: Arc<Core>) -> Result<MadeKey, E2eeAnswer> {
    match core.e2ee_recovery_make().await {
        E2eeRecoveryMade::Shown {
            draft,
            key,
            replaces,
        } => Ok(MadeKey {
            draft,
            key: Secret(key.as_str().to_owned().into()),
            replaces,
        }),
        E2eeRecoveryMade::No(answer) => Err(answer),
    }
}

impl ServerRoot {
    /// This session's screens, made on first need.
    pub(super) fn e2ee_screens(&mut self, cx: &mut Context<Self>) -> Entity<E2eeScreens> {
        if let Some(e2ee) = &self.e2ee {
            return e2ee.screens.clone();
        }
        let screens = cx.new(E2eeScreens::new);
        let subscription = cx.subscribe(&screens, Self::on_e2ee);
        self.e2ee = Some(ServerE2ee {
            screens: screens.clone(),
            name: None,
            told: HashSet::new(),
            toasts: HashSet::new(),
            _subscription: subscription,
        });
        screens
    }

    pub(super) fn name_e2ee(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if let Some(e2ee) = &mut self.e2ee {
            e2ee.name = name.clone();
            e2ee.screens
                .update(cx, |screens, cx| screens.set_server(name, cx));
        }
    }

    /// `Core::e2ee` changed, or the screens were just made. `visible`: a toast would be seen.
    pub(super) fn e2ee_changed(
        &mut self,
        name: Option<String>,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        self.show_e2ee(core.e2ee(), name, visible, cx);
    }

    /// [`Self::e2ee_changed`] with the view read.
    pub(super) fn show_e2ee(
        &mut self,
        view: E2eeView,
        name: Option<String>,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        // With encrypted chats off none are made for it.
        if self.e2ee.is_none() && view == Default::default() {
            return;
        }
        let screens = self.e2ee_screens(cx);
        self.name_e2ee(name, cx);
        screens.update(cx, |screens, cx| screens.set_view(view, cx));
        if visible {
            self.tell_e2ee(cx);
        }
        cx.notify();
    }

    fn untold(&self, cx: &App) -> Vec<E2eeNotice> {
        let Some(e2ee) = &self.e2ee else {
            return Vec::new();
        };
        let view = e2ee.screens.read(cx).view();
        view.notices
            .iter()
            .filter(|notice| !e2ee.told.contains(&notice.key))
            .cloned()
            .collect()
    }

    /// Whether a notice waits for the window to be seen.
    pub(super) fn has_untold_e2ee(&self, cx: &App) -> bool {
        !self.untold(cx).is_empty()
    }

    /// Toasts the notices not yet toasted, then tells core they were shown. A danger one stays
    /// until it is closed.
    pub(super) fn tell_e2ee(&mut self, cx: &mut Context<Self>) {
        let notices = self.untold(cx);
        if notices.is_empty() {
            return;
        }
        let toasts = self.toasts();
        let core = self.core();
        let runtime = self.services.as_ref().map(|services| services.exec.clone());
        let window = self.window;
        for notice in notices {
            let Some(e2ee) = &mut self.e2ee else {
                return;
            };
            e2ee.told.insert(notice.key.clone());
            let id = notice_id(&self.id, &notice.key);
            e2ee.toasts.insert(id.clone());
            let message = named(e2ee.name.as_deref(), &notice.text);
            let mut request = ToastRequest::new(message).id(id);
            if notice.danger {
                request = request.danger();
            }
            if let Some(action) = notice.action {
                let this = cx.weak_entity();
                request = request.action(action, move |_, cx| {
                    this.update(cx, |_, cx| cx.emit(ServerEvent::SeeDevices))
                        .ok();
                });
            }
            let (core, exec, key) = (core.clone(), runtime.clone(), notice.key);
            let (this, toasts) = (cx.weak_entity(), toasts.clone());
            // Deferred: this may run inside the window's own update.
            cx.defer(move |cx| {
                toasts.show(request, cx);
                let (Some(core), Some(exec)) = (core, exec) else {
                    return;
                };
                window
                    .update(cx, |_, window, cx| {
                        this.update(cx, |_, cx| {
                            exec.run(
                                window,
                                cx,
                                async move { core.e2ee_dismiss(key).await },
                                |_, _, _, _| {},
                            );
                        })
                        .ok();
                    })
                    .ok();
            });
        }
    }

    /// A toast of this server. What says the same replaces it; what says something else, about
    /// another device or from another server, stands beside it.
    pub(super) fn say_e2ee(&mut self, text: &str, danger: bool, cx: &mut Context<Self>) {
        let id = said_id(&self.id, text);
        if let Some(e2ee) = &mut self.e2ee {
            e2ee.toasts.insert(id.clone());
        }
        let name = self.e2ee.as_ref().and_then(|e2ee| e2ee.name.as_deref());
        let mut request = ToastRequest::new(named(name, text)).id(id);
        request = if danger {
            request.danger()
        } else {
            request.positive()
        };
        let toasts = self.toasts();
        cx.defer(move |cx| {
            toasts.show(request, cx);
        });
    }

    /// The session is over: what it said goes with it.
    pub(super) fn dismiss_e2ee_toasts(&mut self, cx: &mut Context<Self>) {
        let Some(e2ee) = &mut self.e2ee else {
            return;
        };
        let ids: Vec<String> = e2ee.toasts.drain().collect();
        let toasts = self.toasts();
        // After the ones still on their way to being shown.
        cx.defer(move |cx| {
            for id in ids {
                toasts.dismiss(&id, cx);
            }
        });
    }

    fn on_e2ee(
        &mut self,
        screens: Entity<E2eeScreens>,
        event: &E2eeUiEvent,
        cx: &mut Context<Self>,
    ) {
        if let E2eeUiEvent::Say { text, danger } = event {
            self.say_e2ee(text, *danger, cx);
            return;
        }
        // The rest wants the window, which an event does not bring.
        let (this, window, event) = (cx.weak_entity(), self.window, event.clone());
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.run_e2ee(screens, event, window, cx);
                    })
                    .ok();
                })
                .ok();
        });
    }

    fn run_e2ee(
        &mut self,
        screens: Entity<E2eeScreens>,
        event: E2eeUiEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        match event {
            E2eeUiEvent::Tap { seq, tap } => {
                let screens = screens.downgrade();
                exec.run(window, cx, run(core, tap), move |_, answer, window, cx| {
                    screens
                        .update(cx, |screens, cx| screens.answered(seq, answer, window, cx))
                        .ok();
                });
            }
            E2eeUiEvent::MakeKey { seq } => {
                let screens = screens.downgrade();
                exec.run(window, cx, make_key(core), move |_, made, _, cx| {
                    screens
                        .update(cx, |screens, cx| screens.made(seq, made, cx))
                        .ok();
                });
            }
            E2eeUiEvent::SignOutSession { session_id, name } => exec.run(
                window,
                cx,
                async move { core.revoke_session(session_id).await },
                move |this, result, _, cx| {
                    let text = match result {
                        Ok(()) => semaphore_core::e2ee::words::signed_out_still_listed(&name),
                        Err(error) => {
                            log::warn!("signing a device out failed: {error}");
                            semaphore_core::e2ee::words::FAILED.to_owned()
                        }
                    };
                    this.say_e2ee(&text, true, cx);
                },
            ),
            E2eeUiEvent::RevokeOthers { still_listed } => {
                if let Some(tab) = self.account.sessions_tab() {
                    self.revoke_other_sessions(&tab, still_listed, window, cx);
                }
            }
            E2eeUiEvent::SessionsChanged => {
                core.invalidate(&semaphore_core::cache::keys::op(
                    semaphore_core::cache::keys::SESSIONS,
                ));
                self.refresh_sessions(cx);
            }
            E2eeUiEvent::Retry => core.e2ee_retry(),
            E2eeUiEvent::Say { .. } => {}
        }
    }
}

pub(super) fn notice_id(server: &semaphore_core::servers::ServerId, key: &str) -> String {
    format!("e2ee-{server:?}-{key}")
}

pub(super) fn said_id(server: &semaphore_core::servers::ServerId, text: &str) -> String {
    format!("e2ee-said-{server:?}-{text}")
}

fn named(server: Option<&str>, text: &str) -> String {
    match server {
        Some(server) => format!("{server}: {text}"),
        None => text.to_owned(),
    }
}

impl AppRoot {
    /// A window out of sight shows no toast.
    fn e2ee_visible(cx: &App) -> bool {
        !cx.try_global::<crate::desktop::DesktopShell>()
            .is_some_and(|shell| shell.is_hidden())
    }

    fn e2ee_name(&self, id: &semaphore_core::servers::ServerId, cx: &App) -> Option<String> {
        self.has_several().then(|| self.server_name(id, cx))
    }

    /// A server's `ViewKey::E2ee`, on screen or waiting.
    pub(super) fn e2ee_on_core(
        &mut self,
        id: &semaphore_core::servers::ServerId,
        cx: &mut Context<Self>,
    ) {
        let name = self.e2ee_name(id, cx);
        let visible = Self::e2ee_visible(cx);
        let root = self
            .server_roots()
            .find(|root| root.read(cx).id == *id)
            .cloned();
        if let Some(root) = root {
            root.update(cx, |server, cx| server.e2ee_changed(name, visible, cx));
            cx.notify();
        }
    }

    /// The one dialog of any server's encrypted chats: what the person opened, else a question,
    /// the server on screen first. A question waits while any other dialog, menu or popover is
    /// open. Notices that waited for the window are shown.
    pub(super) fn e2ee_overlay(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let visible = Self::e2ee_visible(cx);
        let roots: Vec<Entity<ServerRoot>> = self.server_roots().cloned().collect();
        let mut best: Option<(u8, Entity<E2eeScreens>)> = None;
        for root in roots {
            if visible && root.read(cx).has_untold_e2ee(cx) {
                let root = root.downgrade();
                cx.defer(move |cx| {
                    root.update(cx, |server, cx| server.tell_e2ee(cx)).ok();
                });
            }
            let id = root.read(cx).id.clone();
            let name = self.e2ee_name(&id, cx);
            root.update(cx, |server, cx| server.name_e2ee(name, cx));
            let Some(screens) = root.read(cx).e2ee.as_ref().map(|e| e.screens.clone()) else {
                continue;
            };
            if screens.read(cx).question_held(window, cx) {
                continue;
            }
            let rank = screens.read(cx).dialog_rank();
            if rank > best.as_ref().map_or(0, |(rank, _)| *rank) {
                best = Some((rank, screens));
            }
        }
        best.map(|(_, screens)| screens.into_any_element())
    }

    /// "See my devices", of whichever server said it.
    pub(super) fn see_e2ee_devices(
        &mut self,
        server: semaphore_core::servers::ServerId,
        cx: &mut Context<Self>,
    ) {
        let (this, window) = (cx.weak_entity(), self.window);
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        if this.show_server(&server, window, cx) {
                            this.open_settings(SettingsTab::Sessions, cx);
                        }
                    })
                    .ok();
                })
                .ok();
        });
    }
}
