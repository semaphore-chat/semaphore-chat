//! Adding a server while the app runs, removing one, and what a server's menu does (#1575).
//!
//! **Adding** is today's connect and sign-in screens over the running app, with Cancel. A server
//! that answered gets a stack of its own at once and waits for the sign-in like any other, but
//! nothing of it goes into the list or the settings until someone is signed in: Cancel, or going
//! to another server, closes the stack and deletes what the secret store got for it. The other
//! servers, and a call on one of them, go on meanwhile.
//!
//! **Removing** marks the entry first, so that a start after the app was killed halfway finishes
//! it (`services::start`), then signs out, then takes away everything kept under the server's id
//! and address. It finishes here whether or not the server could be told.

use super::AppRoot;
use super::several::Stale;
use crate::services::{Builder, Other, delete_folders, forget_server, shares_address};
use gpui_kit::*;
use semaphore_core::CoreError;
use semaphore_core::deep_links::AppLink;
use semaphore_core::links::{ServerScheme, canonical_server_url, split_server_input};
use semaphore_core::model::{ProbeOutcome, SessionState};
use semaphore_core::servers::{self, ServerEntry, ServerId, ServerList};
use semaphore_ui::auth::{
    AuthEvent, AuthScreen, AuthStep, SETUP_NEEDED_NOTICE, clean_server_name, probe_problem_text,
};
use semaphore_ui::nav::DeepLink;
use semaphore_ui::settings::{
    ChooseServerDialog, ChooseServerEvent, REMOVE_NOT_HEARD, RemoveServerDialog, RemoveServerEvent,
    ServerNameDialog, ServerNameEvent,
};
use semaphore_ui::shell::ServerAction;
use std::sync::Arc;
use std::time::Duration;

/// How long a removal waits for the server to hear the sign-out before finishing without it.
const SIGN_OUT_WAIT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 });

/// A server being added.
pub(super) struct Adding {
    /// Where Cancel goes back to.
    pub(super) back: ServerId,
    /// The connect step.
    pub(super) screen: Entity<AuthScreen>,
    _subscription: Subscription,
    /// The test being waited for; the answer to an earlier one is dropped.
    attempt: u64,
    /// That test's stack, held here so that giving the add up closes it at once.
    testing: Option<Other>,
    /// The server on screen for its sign-in, once one answered.
    pub(super) pending: Option<ServerId>,
    name: Option<String>,
    /// The code of the invite link typed as the address: its page opens once signed in.
    invite: Option<String>,
}

/// The dialogs a server's menu opens.
pub(super) enum ServerDialog {
    Remove {
        id: ServerId,
        dialog: Entity<RemoveServerDialog>,
        _subscription: Subscription,
    },
    Name {
        dialog: Entity<ServerNameDialog>,
        _subscription: Subscription,
    },
    /// Which server a link is for.
    Choose {
        dialog: Entity<ChooseServerDialog>,
        _subscription: Subscription,
    },
}

impl ServerDialog {
    pub(super) fn element(&self) -> AnyElement {
        match self {
            Self::Remove { dialog, .. } => dialog.clone().into_any_element(),
            Self::Name { dialog, .. } => dialog.clone().into_any_element(),
            Self::Choose { dialog, .. } => dialog.clone().into_any_element(),
        }
    }
}

/// The builder's blocking work, off the main thread.
fn opening(
    builder: Arc<Builder>,
    entry: Option<ServerEntry>,
) -> async_channel::Receiver<Result<Other, String>> {
    let (sender, opened) = async_channel::bounded(1);
    std::thread::spawn(move || {
        sender.send_blocking(builder.open(entry.as_ref())).ok();
    });
    opened
}

pub(super) fn entry_of(id: ServerId, url: String, name: Option<String>) -> ServerEntry {
    ServerEntry {
        id,
        url,
        name,
        account: None,
        communities: Vec::new(),
        legacy: false,
        notifications: true,
        removing: false,
        extra: Default::default(),
    }
}

impl AppRoot {
    fn builder(&self, cx: &App) -> Option<Arc<Builder>> {
        self.services(cx)?.builder.clone()
    }

    /// The open server at this address, whichever way it is spelled.
    pub(super) fn server_at_address(&self, url: &str, cx: &App) -> Option<ServerId> {
        let pending = self.pending_add();
        self.server_roots()
            .map(|server| server.read(cx).id.clone())
            .filter(|id| Some(id) != pending)
            .find(|id| {
                self.url_of(id, cx)
                    .is_some_and(|known| servers::same_address(&known, url))
            })
    }

    pub(super) fn pending_add(&self) -> Option<&ServerId> {
        self.several.adding.as_ref()?.pending.as_ref()
    }

    /// The connect step over the app, on its way to a new server.
    pub(super) fn open_add_server(
        &mut self,
        prefill: Option<String>,
        notice: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.several.adding.is_some() || self.builder(cx).is_none() {
            return;
        }
        // One sign-in at a time: one still waiting for the browser gives way.
        if let Some(core) = self.core(cx) {
            core.cancel_browser_sign_in();
        }
        self.close_viewer(Some(window), cx);
        self.ptt_release(cx);
        let screen = cx.new(|cx| {
            let mut screen = AuthScreen::new(
                AuthStep::ServerUrl {
                    testing: false,
                    error: None,
                },
                window,
                cx,
            );
            screen.set_server_cancel(true, cx);
            screen.set_server_notice(notice, cx);
            if let Some(url) = &prefill {
                screen.set_server_url(url, window, cx);
            }
            screen
        });
        let subscription =
            cx.subscribe_in(&screen, window, |root, _, event, window, cx| match event {
                AuthEvent::ConnectServer { url, name } => {
                    root.connect_added(url.clone(), name.clone(), window, cx)
                }
                AuthEvent::CancelChangeServer => root.cancel_add_server(window, cx),
                _ => {}
            });
        self.several.adding = Some(Adding {
            back: self.server_id(cx),
            screen,
            _subscription: subscription,
            attempt: 0,
            testing: None,
            pending: None,
            name: None,
            invite: None,
        });
        cx.notify();
    }

    /// Cancel: back where the person was, with nothing of the new server left.
    pub(super) fn cancel_add_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(adding) = &self.several.adding else {
            return;
        };
        match adding.pending.clone() {
            // Leaving it discards it (`leaving_add`).
            Some(_) => {
                let back = adding.back.clone();
                self.show_server(&back, window, cx);
            }
            None => self.end_add(cx),
        }
        cx.notify();
    }

    /// Another server is shown: an add that hadn't signed in is given up.
    pub(super) fn leaving_add(&mut self, to: &ServerId, cx: &mut Context<Self>) {
        match &self.several.adding {
            Some(adding) if adding.pending.as_ref() != Some(to) => {}
            _ => return,
        }
        self.end_add(cx);
    }

    /// The add is over, with whatever it had open and hadn't kept. A server that was on screen
    /// for its sign-in has to be off it by now.
    fn end_add(&mut self, cx: &mut Context<Self>) {
        let Some(adding) = self.several.adding.take() else {
            return;
        };
        if let Some(other) = adding.testing {
            self.close_untaken(other, cx);
        }
        if let Some(pending) = adding.pending {
            self.discard_stack(&pending, cx);
        }
    }

    /// Closes the stack of a test nobody will take.
    fn close_untaken(&mut self, other: Other, cx: &App) {
        other.services.close();
        self.forget_secrets(other.entry.url, cx);
    }

    /// Quitting with an add under way: nothing of it stays. Its server is on screen or not yet
    /// open, and the app's end closes it. **Blocks** while its secrets are deleted.
    pub(super) fn abandon_add_for_quit(&mut self, cx: &mut Context<Self>) {
        let pending = self.pending_add().cloned();
        let mut urls = Vec::new();
        if let Some(id) = &pending {
            if let Some(services) = self
                .server_root_of(id, cx)
                .and_then(|server| server.read(cx).services.clone())
            {
                services.end_sessions();
                services.close();
            }
            urls.extend(self.url_of(id, cx));
        }
        urls.retain(|url| self.server_at_address(url, cx).is_none());
        if let Some(other) = self.several.adding.take().and_then(|adding| adding.testing) {
            other.services.close();
            if self.server_at_address(&other.entry.url, cx).is_none() {
                urls.push(other.entry.url);
            }
        }
        let Some(builder) = self.builder(cx) else {
            return;
        };
        for url in urls.iter().filter(|url| !url.is_empty()) {
            builder.forget(url);
        }
    }

    fn add_step(&mut self, testing: bool, error: Option<String>, cx: &mut Context<Self>) {
        if let Some(adding) = &self.several.adding {
            adding.screen.update(cx, |screen, cx| {
                screen.set_step(AuthStep::ServerUrl { testing, error }, cx)
            });
        }
    }

    fn connect_added(
        &mut self,
        url: String,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An invite link typed as the address: for a server we have, its page there; for one we
        // don't, that server is added first.
        let mut invite = None;
        let url = match self.server_for_link(servers::LinkSource::Pasted, &url, cx) {
            servers::LinkRoute::Open {
                server,
                link: AppLink::Invite { invite_code },
            } => {
                self.end_add(cx);
                self.show_server(&server, window, cx);
                self.open_link(DeepLink::Invite { invite_code }, cx);
                cx.notify();
                return;
            }
            servers::LinkRoute::AddServer { url, invite_code } => {
                invite = Some(invite_code);
                url
            }
            _ => url,
        };
        let url = match canonical_server_url(&split_server_input(&url, ServerScheme::Https)) {
            Ok(url) => url,
            Err(error) => {
                self.add_step(false, Some(error.to_string()), cx);
                return;
            }
        };
        // An address the app already has opens that server.
        if let Some(known) = self.server_at_address(&url, cx) {
            self.end_add(cx);
            self.show_server(&known, window, cx);
            if let Some(invite_code) = invite {
                self.open_link(DeepLink::Invite { invite_code }, cx);
            }
            cx.notify();
            return;
        }
        let (Some(builder), Some(id)) = (self.builder(cx), ServerId::random()) else {
            return;
        };
        let Some(adding) = &mut self.several.adding else {
            return;
        };
        adding.attempt += 1;
        let attempt = adding.attempt;
        if invite.is_some() {
            let notice = format!("Add {} to use this invite", super::server_label(&url));
            adding.screen.update(cx, |screen, cx| {
                screen.set_server_url(&url, window, cx);
                screen.set_server_notice(Some(notice), cx);
            });
        }
        adding.invite = invite;
        if let Some(earlier) = adding.testing.take() {
            self.close_untaken(earlier, cx);
        }
        self.add_step(true, None, cx);
        let name = name.as_deref().and_then(clean_server_name);
        let opened = opening(builder, Some(entry_of(id, url.clone(), name)));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(other)) = opened.recv().await else {
                this.update(cx, |this, cx| {
                    if this.testing_added(attempt) {
                        let error = "Couldn't open that server. Try again.";
                        this.add_step(false, Some(error.into()), cx)
                    }
                })
                .ok();
                return;
            };
            let (core, exec) = (other.services.core.clone(), other.services.exec.clone());
            let held = this.update(cx, |this, cx| match &mut this.several.adding {
                Some(adding) if adding.attempt == attempt => adding.testing = Some(other),
                _ => this.close_untaken(other, cx),
            });
            if held.is_err() {
                return;
            }
            let Ok(answer) =
                cx.update(|_, cx| exec.task(cx, async move { Ok(core.test_server(url).await) }))
            else {
                return;
            };
            let Ok(answer) = answer.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.added_tested(attempt, answer, window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Whether the test numbered `attempt` is still the one waited for.
    fn testing_added(&self, attempt: u64) -> bool {
        self.several
            .adding
            .as_ref()
            .is_some_and(|adding| adding.attempt == attempt && adding.pending.is_none())
    }

    fn added_tested(
        &mut self,
        attempt: u64,
        answer: Result<ProbeOutcome, CoreError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.testing_added(attempt) {
            return;
        }
        let Some(other) = self.several.adding.as_mut().and_then(|a| a.testing.take()) else {
            return;
        };
        let info = match answer {
            Ok(ProbeOutcome::Ok { info }) if !info.needs_setup => Ok(info),
            Ok(ProbeOutcome::Ok { .. }) => Err(SETUP_NEEDED_NOTICE.to_owned()),
            Ok(outcome) => Err(probe_problem_text(&outcome).unwrap_or_default()),
            Err(error) => Err(format!("Couldn't reach that server: {error}")),
        };
        let info = match info {
            Ok(info) => info,
            Err(error) => {
                self.close_untaken(other, cx);
                self.add_step(false, Some(error), cx);
                return;
            }
        };
        other.services.core.adopt_server(info.clone());
        let id = other.entry.id.clone();
        let name = other.entry.name.clone().or_else(|| info.name.clone());
        let shown = name
            .clone()
            .unwrap_or_else(|| super::server_label(&info.url));
        self.add_server(other, window, cx);
        self.waiting_for_sign_in(&id, (info.url.clone(), shown.clone()), info.clone());
        if let Some(adding) = &mut self.several.adding {
            adding.pending = Some(id.clone());
            adding.name = name;
        }
        self.show_server(&id, window, cx);
        if let Some(auth) = self.auth.clone() {
            let step = self.sign_in_step(info.url, shown, None, cx);
            auth.update(cx, |auth, cx| {
                auth.set_registration(info.registration, cx);
                auth.set_step(step, cx);
            });
        }
        cx.notify();
    }

    /// The new server's sign-in succeeded: now it is kept.
    pub(super) fn commit_added(&mut self, cx: &mut Context<Self>) {
        let id = self.server_id(cx);
        if self.pending_add() != Some(&id) {
            return;
        }
        let Some(adding) = self.several.adding.take() else {
            return;
        };
        let name = adding.name;
        if let Some(invite_code) = adding.invite {
            let (window, root) = (self.window, cx.weak_entity());
            // Later: the screens the invite's page opens over are built first.
            cx.defer(move |cx| {
                window
                    .update(cx, |_, _, cx| {
                        root.update(cx, |root, cx| {
                            root.open_link(DeepLink::Invite { invite_code }, cx)
                        })
                        .ok();
                    })
                    .ok();
            });
        }
        let Some(services) = self.services(cx) else {
            return;
        };
        let Some(url) = services.backend.server_url() else {
            return;
        };
        let data_dir = services.data_dir.clone();
        {
            let (data_dir, id, url, name) =
                (data_dir.clone(), id.clone(), url.clone(), name.clone());
            self.list_job(
                move || {
                    for old in servers::add_server(&data_dir, &id, &url, name.as_deref()) {
                        delete_folders(&data_dir, &old);
                    }
                },
                cx,
            );
        }
        // The others' entries as saved, and this one's as it is about to be.
        self.read_server_list(&data_dir, cx);
        self.note_added(entry_of(id, url, name));
        self.say_call_elsewhere(cx);
        self.push_servers_view(cx);
    }

    /// Deletes what the secret store holds for an address no open server has.
    fn forget_secrets(&mut self, url: String, cx: &App) {
        if url.is_empty() || self.server_at_address(&url, cx).is_some() {
            return;
        }
        if let Some(builder) = self.builder(cx) {
            std::thread::spawn(move || builder.forget(&url));
        }
    }

    /// Closes a server that was never saved.
    fn discard_stack(&mut self, id: &ServerId, cx: &mut Context<Self>) {
        let Some((services, url)) = self.take_server(id, cx) else {
            return;
        };
        if let Some(services) = services {
            services.end_sessions();
            services.close();
        }
        if let Some(url) = url {
            self.forget_secrets(url, cx);
        }
    }

    // ---- A server's menu. ----

    pub(super) fn server_action(
        &mut self,
        id: &ServerId,
        action: ServerAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ServerAction::Settings => {
                let page = semaphore_ui::settings::ServerPage::Tab(
                    semaphore_ui::settings::SettingsTab::Notifications,
                );
                if self.has_several() {
                    self.open_server_settings(id, page, window, cx);
                } else {
                    self.open_settings(semaphore_ui::settings::SettingsTab::Notifications, cx);
                }
            }
            ServerAction::SignIn => {
                if self.can_show(id, cx) {
                    self.show_server(id, window, cx);
                }
            }
            ServerAction::ToggleNotifications => {
                if let Some(server) = self.server_root_of(id, cx) {
                    let on = server.read(cx).quiet;
                    self.set_server_notifications(id, on, cx);
                }
            }
            ServerAction::CopyAddress => {
                if let Some(url) = self.url_of(id, cx) {
                    cx.write_to_clipboard(ClipboardItem::new_string(url));
                    self.toasts()
                        .show(semaphore_ui::kit::ToastRequest::new("Address copied"), cx);
                }
            }
            ServerAction::Rename => self.open_server_name(id, window, cx),
            ServerAction::Remove => self.open_remove_server(id, window, cx),
        }
    }

    /// This device's switch for one server: off, it raises no notification, sound or badge.
    pub(super) fn set_server_notifications(
        &mut self,
        id: &ServerId,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.server_root_of(id, cx) else {
            return;
        };
        server.update(cx, |server, _| server.set_quiet(!on));
        if let Some(services) = self.services(cx) {
            let (data_dir, id) = (services.data_dir.clone(), id.clone());
            self.list_job(
                move || servers::record_notifications(&data_dir, &id, on),
                cx,
            );
        }
        if !on {
            self.stop_ring_unless_one_rings(cx);
        }
        if self.has_several() {
            self.push_servers_view(cx);
        } else {
            server.update(cx, |server, cx| server.refresh_badge(cx));
            self.refresh_server_menu(cx);
        }
        cx.notify();
    }

    fn open_server_name(&mut self, id: &ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.url_of(id, cx) else {
            return;
        };
        let name = self.server_name(id, cx);
        let dialog = cx.new(|cx| ServerNameDialog::new(&url, &name, window, cx));
        let id = id.clone();
        let subscription = cx.subscribe_in(&dialog, window, move |root, _, event, _, cx| {
            if let ServerNameEvent::Save { name } = event {
                root.name_server(&id, name.clone(), cx);
            }
            root.several.dialog = None;
            cx.notify();
        });
        self.several.dialog = Some(ServerDialog::Name {
            dialog,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// The name this device calls a server, or with none the server's own.
    pub(super) fn name_server(
        &mut self,
        id: &ServerId,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(url) = self.url_of(id, cx) else {
            return;
        };
        if !self.has_several() {
            self.rename_server(url, name, cx);
            return;
        }
        let own = self
            .server_root_of(id, cx)
            .and_then(|server| server.read(cx).core())
            .and_then(|core| core.server_info())
            .and_then(|info| info.name);
        let name = name.or(own);
        self.set_listed_name(id, name.clone());
        let shown = name.clone().unwrap_or_else(|| super::server_label(&url));
        self.with_server(id, cx, |this, _| this.server = Some((url, shown)));
        if let Some(services) = self.services(cx) {
            let (data_dir, id) = (services.data_dir.clone(), id.clone());
            self.list_job(
                move || servers::rename_entry(&data_dir, &id, name.as_deref()),
                cx,
            );
        }
        self.mark_stale(Stale::ALL, cx);
    }

    /// A link that names no server: asks which one it is for, then opens it there.
    pub(super) fn open_choose_server(
        &mut self,
        link: DeepLink,
        servers: Vec<ServerId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = match link {
            DeepLink::ResetPassword { .. } => "Which server is this password reset for?",
            _ => "Which server is this invite for?",
        };
        let servers: Vec<(ServerId, String)> = servers
            .into_iter()
            .map(|id| {
                let name = self.server_name(&id, cx);
                (id, name)
            })
            .collect();
        let dialog = cx.new(|_| ChooseServerDialog::new(title, servers));
        let subscription = cx.subscribe_in(&dialog, window, move |root, _, event, window, cx| {
            root.several.dialog = None;
            if let ChooseServerEvent::Chosen(id) = event
                && root.show_server(id, window, cx)
            {
                root.open_link(link.clone(), cx);
            }
            cx.notify();
        });
        self.several.dialog = Some(ServerDialog::Choose {
            dialog,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(super) fn open_remove_server(
        &mut self,
        id: &ServerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.several.dialog.is_some() || self.leaving.is_some() || self.url_of(id, cx).is_none()
        {
            return;
        }
        let Some(core) = self
            .server_root_of(id, cx)
            .and_then(|server| server.read(cx).core())
        else {
            return;
        };
        // A session the server can't be told about now may stay listed there.
        let reached = core.connection() == semaphore_core::ConnectionState::Connected
            || (matches!(core.session(), SessionState::SignedOut)
                && self.restore_of(id, cx) == Some(&super::Restore::Idle));
        let name = self.server_name(id, cx);
        // Where core can't be asked, unreachable or signed out, the keys stay, and that is said.
        let signed_out = matches!(core.session(), SessionState::SignedOut);
        let keys = (!reached || signed_out) && self.keys_kept_for(id, cx);
        let dialog = cx.new(|_| {
            let dialog = RemoveServerDialog::new(name, !reached);
            if keys { dialog.with_keys() } else { dialog }
        });
        let id = id.clone();
        let subscription = cx.subscribe_in(&dialog, window, |root, _, event, window, cx| {
            match event {
                RemoveServerEvent::Remove => root.remove_server(window, cx),
                RemoveServerEvent::Cancel => root.several.dialog = None,
            }
            cx.notify();
        });
        self.several.dialog = Some(ServerDialog::Remove {
            id,
            dialog,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// "Remove this server" was pressed. Removing it is signing out of it: where core has a say,
    /// that comes first, before anything of the server is dropped or recorded.
    fn remove_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ServerDialog::Remove { id, dialog, .. }) = &self.several.dialog else {
            return;
        };
        let (id, promised) = (id.clone(), dialog.read(cx).keeps_keys());
        if self.has_keys_to_ask_about(&id, cx) {
            self.several.dialog = None;
            self.ask_to_leave(id, true, promised, window, cx);
        } else {
            self.remove_now(id, window, cx);
        }
    }

    pub(super) fn remove_now(&mut self, id: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = match &self.several.dialog {
            Some(ServerDialog::Remove { dialog, .. }) => Some(dialog.clone()),
            _ => None,
        };
        let server = self.server_root_of(&id, cx);
        let (Some(services), Some(url), Some(builder)) = (
            server.and_then(|server| server.read(cx).services.clone()),
            self.url_of(&id, cx),
            self.builder(cx),
        ) else {
            self.leaving = None;
            return;
        };
        if let Some(dialog) = dialog {
            dialog.update(cx, |dialog, cx| dialog.set_busy(cx));
        }
        self.several.removing = Some(id.clone());
        let data_dir = services.data_dir.clone();
        let list = ServerList::load(&data_dir, servers::read_last_server(&data_dir).as_deref());
        // By address for a list that hasn't caught up with a first sign-in.
        let entry = list
            .servers
            .iter()
            .find(|entry| entry.id == id)
            .or_else(|| list.entry(&url))
            .cloned()
            .unwrap_or_else(|| entry_of(id.clone(), url, None));
        let shared = shares_address(&list, &entry);
        let last = self.server_roots().all(|server| server.read(cx).id == id);
        let core = services.core.clone();
        let marked = entry.id.clone();
        let task = services.exec.task(cx, async move {
            // Before anything else, so that a kill from here on is finished at the next start.
            tokio::task::spawn_blocking(move || servers::record_removing(&data_dir, &marked))
                .await
                .ok();
            core.cancel_restore();
            let heard = match tokio::time::timeout(SIGN_OUT_WAIT, core.sign_out()).await {
                Ok(Ok(())) => true,
                Ok(Err(error)) => {
                    log::warn!("signing out of a removed server: {error}");
                    true
                }
                Err(_) => {
                    log::warn!("a removed server didn't answer the sign-out");
                    false
                }
            };
            Ok(heard)
        });
        let blank = last.then(|| opening(builder, None));
        cx.spawn_in(window, async move |this, cx| {
            let heard = task.await.unwrap_or(false);
            let blank = match blank {
                Some(opened) => opened.recv().await.ok().and_then(Result::ok),
                None => None,
            };
            this.update_in(cx, |this, window, cx| {
                let removal = Removal {
                    entry,
                    shared,
                    heard,
                };
                this.finish_removal(id, removal, blank, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn finish_removal(
        &mut self,
        id: ServerId,
        removal: Removal,
        blank: Option<Other>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Removal {
            entry,
            shared,
            heard,
        } = removal;
        self.leaving = None;
        // Only the question this answers: another may be up by now.
        if matches!(self.several.dialog, Some(ServerDialog::Remove { .. })) {
            self.several.dialog = None;
        }
        if id == self.server_id(cx) {
            // The next one signed in, else any, else the empty connect screen.
            let next = self
                .cores(cx)
                .into_iter()
                .filter(|(other, _)| *other != id)
                .max_by_key(|(_, core)| matches!(core.session(), SessionState::SignedIn { .. }))
                .map(|(other, _)| other);
            let next = match (next, blank) {
                (Some(next), _) => next,
                (None, Some(blank)) => {
                    let next = blank.entry.id.clone();
                    self.add_server(blank, window, cx);
                    next
                }
                (None, None) => {
                    self.several.removing = None;
                    return;
                }
            };
            self.show_server(&next, window, cx);
        }
        let Some(builder) = self.builder(cx) else {
            return;
        };
        self.cancel_downloads(Some(&id), cx);
        let Some((services, _)) = self.take_server(&id, cx) else {
            return;
        };
        if let Some(services) = &services {
            // Whatever the sign-out didn't end, or what a sign-in under way would still make.
            services.end_sessions();
            if !heard {
                // The call's media, if the sign-out never came to it.
                let core = services.core.clone();
                services.exec.fire(async move {
                    if core.voice().room.is_some()
                        && let Err(error) = core.leave_voice().await
                    {
                        log::warn!("leaving a removed server's call: {error}");
                    }
                });
            }
            services.close();
        }
        if !heard {
            let notice = semaphore_ui::kit::ToastRequest::new(REMOVE_NOT_HEARD);
            self.toasts().show(notice, cx);
        }
        let url = entry.url.clone();
        let legacy = entry.legacy;
        if !shared {
            self.update_settings(cx, |settings| settings.forget_server(&url, legacy));
        }
        if let Some(data_dir) = self.services(cx).map(|s| s.data_dir.clone()) {
            let next = self.server.as_ref().map(|(url, _)| url.clone());
            self.list_job(
                move || forget_server(&data_dir, &builder, &entry, next.as_deref(), shared),
                cx,
            );
        }
        if self.has_several() {
            self.say_call_elsewhere(cx);
            self.refresh_appearance(cx);
            self.push_servers_view(cx);
        } else {
            self.leave_several(window, cx);
        }
        self.several.removing = None;
        if let Some((raw, link)) = self.several.held_link.take() {
            self.open_outside_link(&raw, link, window, cx);
        }
        cx.notify();
    }
}

/// What a removal knows once the server was asked to end the session.
struct Removal {
    entry: ServerEntry,
    /// Another entry has the address: what is kept by address stays.
    shared: bool,
    /// Whether the sign-out was answered in time.
    heard: bool,
}
