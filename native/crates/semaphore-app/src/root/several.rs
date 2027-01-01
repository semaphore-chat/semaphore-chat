//! Several signed-in servers at once (#1575). `AppRoot`'s own fields hold the server on screen;
//! every other one waits in a [`Seat`] with its core running, and showing it swaps the two, so
//! each keeps its place. With one server there is no seat and nothing here changes anything.
//! The call, the engine, the sounds, the downloads and the app's settings are the app's, not a
//! server's.

use super::account::Account as AccountArea;
use super::onboarding::Onboarding;
use super::server::ServerChange;
use super::server_root::{self, ServerRoot};
use super::startup::RestoreRetry;
use super::u9::U9Area;
use super::{AppRoot, Restore, apply_os_event};
use crate::OpenUrl;
use crate::conversation::Hidden;
use crate::files::AppMedia;
use crate::runtime::Exec;
use crate::services::{Other, Services};
use crate::settings::Account;
use gpui_kit::*;
use semaphore_core::auth_forms::retry_delay;
use semaphore_core::deep_links::AppLink;
use semaphore_core::model::{LoadState, RestoreOutcome, SessionState, ViewKey, VoiceJoinOptions};
use semaphore_core::platform::{CoreError, KeepAwake, Tray as _};
use semaphore_core::servers::merge::{
    self, ServerCommunities, ServerState, ServerStatus, all_sheet_model, default_pins, dock_model,
};
use semaphore_core::servers::{self, Pin, SavedCommunity, ServerId, ServerList};
use semaphore_core::{ConnectionState, Core, CoreEvent};
use semaphore_platform_desktop::lifecycle::OsEvent;
use semaphore_ui::kit::{ServerMark, emit_core_event};
use semaphore_ui::nav::{DeepLink, Route};
use semaphore_ui::shell::lounge::{DockCommunity, DockPin, DockRest, SheetCommunity, SheetGroup};
use semaphore_ui::shell::{ServersView, ShellEvent};
use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// A server that isn't on screen: what `AppRoot` holds for the one that is.
pub(super) struct Seat {
    server_root: Entity<ServerRoot>,
    server: Option<(String, String)>,
    volumes_of: Option<Account>,
    auth: Option<Entity<semaphore_ui::auth::AuthScreen>>,
    shell: Option<Entity<semaphore_ui::Shell>>,
    shown: Option<SessionState>,
    landed: bool,
    restore: Restore,
    retry: RestoreRetry,
    remembered: Option<String>,
    server_info: Option<semaphore_core::model::ServerInfo>,
    players: Option<semaphore_ui::player::Players>,
    account: AccountArea,
    onboarding: Onboarding,
    u9: U9Area,
    server_change: ServerChange,
    /// Restores its stored session while it waits.
    restoring: Option<Task<()>>,
    _subscription: Subscription,
}

type Heard = Arc<Mutex<Vec<(ServerId, Arc<Core>)>>>;

/// What the app keeps about its servers together.
#[derive(Default)]
pub(super) struct Several {
    parked: Vec<Seat>,
    /// Every server, in the list's order.
    pub(super) order: Vec<ServerId>,
    /// The server a removal is under way for.
    pub(super) removing: Option<ServerId>,
    /// A link from outside that waits for that removal.
    pub(super) held_link: Option<(String, DeepLink)>,
    /// The list's names and saved communities, for a server that hasn't listed its own.
    listed: Vec<servers::ServerEntry>,
    pins: Vec<Pin>,
    /// The room each server's call was last seen in, and whose was the latest to change: the
    /// call's controls stay with that server after its call ends, until another has one.
    rooms: std::collections::HashMap<ServerId, semaphore_core::model::VoiceRoom>,
    call_of: Option<ServerId>,
    /// The start went to another server because the one on screen couldn't be reached.
    fell_back: bool,
    pub(super) inbox: super::several_inbox::CombinedInbox,
    /// "New message" with several servers: the server it starts on, and its dialog.
    pub(super) new_message: Option<super::several_friends::NewMessage>,
    /// The combined screens' parts to rebuild on the next frame.
    stale: Stale,
    pub(super) adding: Option<super::manage::Adding>,
    pub(super) dialog: Option<super::manage::ServerDialog>,
    /// Every server's core, for the thread that watches the OS.
    pub(super) heard: Heard,
    #[cfg(test)]
    pub(super) built: Built,
}

/// Which combined screens something changed.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Stale {
    /// The dock and "All", on every page.
    pub(super) servers: bool,
    pub(super) inbox: bool,
    pub(super) friends: bool,
    pub(super) settings: bool,
}

impl Stale {
    pub(super) const ALL: Self = Self {
        servers: true,
        inbox: true,
        friends: true,
        settings: true,
    };

    fn any(self) -> bool {
        self.servers || self.inbox || self.friends || self.settings
    }
}

/// What was built, for tests: how often each, and each count given to the tray.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Built {
    pub(super) servers: usize,
    pub(super) inbox: usize,
    pub(super) badges: RefCell<Vec<u32>>,
}

/// Every server's files, for pictures drawn from a server that isn't on screen.
pub(super) type Medias = Rc<RefCell<Vec<Rc<AppMedia>>>>;

/// The computer stays awake while any server's core says so, so that one core's "no longer"
/// can't end what another asked for.
pub(super) struct Awake {
    inner: Arc<dyn KeepAwake>,
    holders: Mutex<usize>,
}

impl Awake {
    pub(super) fn new(inner: Arc<dyn KeepAwake>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            holders: Mutex::new(0),
        })
    }

    /// One core's hold.
    pub(super) fn holder(self: &Arc<Self>) -> Arc<dyn KeepAwake> {
        Arc::new(Holder {
            shared: self.clone(),
            holding: AtomicBool::new(false),
        })
    }
}

struct Holder {
    shared: Arc<Awake>,
    holding: AtomicBool,
}

impl KeepAwake for Holder {
    fn set(&self, on: bool) -> Result<(), CoreError> {
        let mut holders = self
            .shared
            .holders
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.holding.swap(on, Ordering::Relaxed) == on {
            return Ok(());
        }
        let before = *holders;
        *holders = if on {
            before + 1
        } else {
            before.saturating_sub(1)
        };
        match (before, *holders) {
            (0, 1) => self.shared.inner.set(true),
            (1, 0) => self.shared.inner.set(false),
            _ => Ok(()),
        }
    }
}

impl AppRoot {
    pub(super) fn has_several(&self) -> bool {
        !self.several.parked.is_empty()
    }

    pub(super) fn seat(&self, id: &ServerId, cx: &App) -> Option<usize> {
        self.several
            .parked
            .iter()
            .position(|seat| seat.server_root.read(cx).id == *id)
    }

    /// Every server's core, the one on screen first.
    pub(super) fn cores(&self, cx: &App) -> Vec<(ServerId, Arc<Core>)> {
        std::iter::once(&self.server_root)
            .chain(self.several.parked.iter().map(|seat| &seat.server_root))
            .filter_map(|server| {
                let server = server.read(cx);
                Some((server.id.clone(), server.core()?))
            })
            .collect()
    }

    /// The server the call is on; with none, the one the last call was on. The one on screen
    /// with one server, or before any call.
    pub(super) fn call_server(&self, cx: &App) -> ServerId {
        let on_screen = self.server_id(cx);
        let cores = self.cores(cx);
        let in_call: Vec<&ServerId> = cores
            .iter()
            .filter(|(_, core)| core.voice().room.is_some())
            .map(|(id, _)| id)
            .collect();
        let latest = self.several.call_of.as_ref();
        if let Some(latest) = latest.filter(|latest| in_call.contains(latest)) {
            return latest.clone();
        }
        if in_call.contains(&&on_screen) {
            return on_screen;
        }
        if let Some(other) = in_call.first() {
            return (*other).clone();
        }
        latest
            .filter(|latest| cores.iter().any(|(id, _)| id == *latest))
            .cloned()
            .unwrap_or(on_screen)
    }

    /// Notes which server's call changed last.
    fn follow_call(&mut self, id: &ServerId, cx: &App) {
        let room = self
            .cores(cx)
            .into_iter()
            .find(|(known, _)| known == id)
            .and_then(|(_, core)| core.voice().room);
        match room {
            Some(room) => {
                if self.several.rooms.insert(id.clone(), room.clone()) != Some(room) {
                    self.several.call_of = Some(id.clone());
                }
            }
            None => {
                self.several.rooms.remove(id);
            }
        }
    }

    /// Shows the server the call is on, for what opens one of its screens.
    pub(super) fn show_call_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_several() {
            let server = self.call_server(cx);
            self.show_server(&server, window, cx);
        }
    }

    /// A server's stack, on screen or waiting; `None` once it is gone.
    pub(super) fn server_root_of(&self, id: &ServerId, cx: &App) -> Option<Entity<ServerRoot>> {
        if *id == self.server_id(cx) {
            return Some(self.server_root.clone());
        }
        self.seat(id, cx)
            .map(|index| self.several.parked[index].server_root.clone())
    }

    pub(super) fn services_of(&self, id: &ServerId, cx: &App) -> Option<Rc<Services>> {
        self.server_root_of(id, cx)?.read(cx).services.clone()
    }

    /// [`Exec::run`] for what the server on screen was asked: the answer acts on that server,
    /// wherever the screen has gone meanwhile, and on nothing once it is gone.
    pub(super) fn run_for_server<R: Send + 'static>(
        &self,
        exec: &Exec,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl Future<Output = R> + Send + 'static,
        done: impl FnOnce(&mut Self, R, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let server = self.server_id(cx);
        exec.run(window, cx, work, move |this, result, window, cx| {
            this.with_server(&server, cx, |this, cx| done(this, result, window, cx));
        });
    }

    /// Whether a server other than the one on screen holds a call.
    pub(super) fn call_held_elsewhere(&self, cx: &App) -> bool {
        let on_screen = self.server_id(cx);
        self.cores(cx)
            .into_iter()
            .any(|(id, core)| id != on_screen && core.voice().room.is_some())
    }

    /// Mute and deafen are the person's own, on this computer: what they are in the call another
    /// server than `core`'s holds. A moderator's mute is that server's and isn't part of it.
    pub(super) fn held_mute(&self, core: &Arc<Core>, cx: &App) -> Option<(bool, bool)> {
        self.cores(cx)
            .into_iter()
            .find(|(_, other)| !Arc::ptr_eq(other, core) && other.voice().room.is_some())
            .map(|(_, other)| other.own_mute())
    }

    /// `options` for a call on `core` that takes over from another server's: it never opens a
    /// microphone, or ears, that the person had shut there.
    pub(super) fn keeping_mute(
        &self,
        mut options: VoiceJoinOptions,
        core: &Arc<Core>,
        cx: &App,
    ) -> VoiceJoinOptions {
        if let Some((muted, deafened)) = self.held_mute(core, cx) {
            options.muted |= muted || deafened;
            options.deafened |= deafened;
        }
        options
    }

    /// The core the call's controls talk to.
    pub(super) fn call_core(&self, cx: &App) -> Option<Arc<Core>> {
        if !self.has_several() {
            return self.core(cx);
        }
        let server = self.call_server(cx);
        self.cores(cx)
            .into_iter()
            .find(|(id, _)| *id == server)
            .map(|(_, core)| core)
    }

    /// Whether a server other than the one on screen is in a call or ringing.
    pub(super) fn call_or_ring_elsewhere(&self, cx: &App) -> bool {
        let on_screen = self.server_id(cx);
        self.cores(cx).into_iter().any(|(id, core)| {
            id != on_screen && (core.voice().room.is_some() || core.incoming_call().is_some())
        })
    }

    /// Whether a ring is waiting on any server: one stopping leaves the others sounding.
    pub(super) fn another_server_rings(&self, cx: &App) -> bool {
        self.has_several()
            && self
                .cores(cx)
                .iter()
                .any(|(_, core)| core.incoming_call().is_some())
    }

    /// A server's address, on screen or waiting.
    pub(super) fn url_of(&self, id: &ServerId, cx: &App) -> Option<String> {
        let server = if *id == self.server_id(cx) {
            self.server.as_ref()
        } else {
            self.seat(id, cx)
                .and_then(|index| self.several.parked[index].server.as_ref())
        };
        server.map(|(url, _)| url.clone())
    }

    /// The name the device calls a server.
    pub(super) fn server_name(&self, id: &ServerId, cx: &App) -> String {
        // The list's name for it: what the person typed, else the server's own.
        if let Some(name) = self
            .several
            .listed
            .iter()
            .find(|entry| entry.id == *id)
            .and_then(|entry| entry.name.clone())
        {
            return name;
        }
        let url = if *id == self.server_id(cx) {
            self.server.as_ref()
        } else {
            self.seat(id, cx)
                .and_then(|index| self.several.parked[index].server.as_ref())
        };
        match url {
            Some((url, _)) => self.saved_server_label(url),
            None => String::new(),
        }
    }

    /// The list's name for the server on screen, with several.
    pub(super) fn listed_name(&self, cx: &App) -> Option<String> {
        if !self.has_several() {
            return None;
        }
        let id = self.server_id(cx);
        self.several
            .listed
            .iter()
            .find(|entry| entry.id == id)
            .and_then(|entry| entry.name.clone())
    }

    /// Takes a second (third, ...) server: its core set up as the first one's was, its events
    /// on the bus, and its stored session restored while it waits.
    pub(super) fn add_server(&mut self, other: Other, window: &mut Window, cx: &mut Context<Self>) {
        let Other {
            entry,
            services,
            events,
        } = other;
        let id = entry.id.clone();
        pump_events(id.clone(), events, cx);
        let server_root = cx.new(|_| {
            ServerRoot::new(
                id.clone(),
                self.config.notifier.clone(),
                self.window,
                self.config.time,
                self.config.clock.clone(),
            )
        });
        let subscription = server_root::subscribe(&server_root, cx);
        let core = services.core.clone();
        core.set_focused(false);
        self.hear(id.clone(), core.clone());
        server_root.update(cx, |server, _| server.set_quiet(!entry.notifications));
        // A stack with no address yet is the empty connect screen.
        let address = (!entry.url.is_empty()).then(|| entry.url.clone());
        let media = self.set_up_core(&services, id.clone(), cx);
        let players = self.players_for(&services, id.clone(), &media);
        let services = Rc::new(services);
        server_root.update(cx, |server, _| {
            server.media = Some(media);
            server.services = Some(services.clone());
        });
        self.several.parked.push(Seat {
            server_root,
            server: address.map(|url| {
                let label = self.saved_server_label(&url);
                (url, label)
            }),
            volumes_of: None,
            auth: None,
            shell: None,
            shown: None,
            landed: false,
            restore: Restore::Idle,
            retry: Default::default(),
            // One not signed in yet has nothing remembered: its first sign-in writes.
            remembered: entry.account.is_some().then(|| entry.url.clone()),
            server_info: None,
            players,
            account: Default::default(),
            onboarding: Default::default(),
            u9: Default::default(),
            server_change: Default::default(),
            restoring: None,
            _subscription: subscription,
        });
        self.opens_servers.set(true);
        if entry.account.is_some() {
            self.restore_parked(&id, window, cx);
        }
    }

    pub(super) fn hear(&mut self, id: ServerId, core: Arc<Core>) {
        self.several
            .heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((id, core));
    }

    /// Where a server about to be added waits, before it is shown.
    pub(super) fn waiting_for_sign_in(
        &mut self,
        id: &ServerId,
        server: (String, String),
        info: semaphore_core::model::ServerInfo,
    ) {
        if let Some(seat) = self.several.parked.last_mut() {
            debug_assert!(seat.server.is_some(), "{id}");
            seat.server = Some(server);
            seat.server_info = Some(info);
        }
    }

    /// The entry of a server that was just saved.
    pub(super) fn note_added(&mut self, entry: servers::ServerEntry) {
        if !self.several.order.contains(&entry.id) {
            self.several.order.push(entry.id.clone());
        }
        match self
            .several
            .listed
            .iter_mut()
            .find(|known| known.id == entry.id)
        {
            Some(known) => known.name = entry.name,
            None => self.several.listed.push(entry),
        }
    }

    pub(super) fn set_listed_name(&mut self, id: &ServerId, name: Option<String>) {
        if let Some(entry) = self.several.listed.iter_mut().find(|entry| entry.id == *id) {
            entry.name = name;
        }
    }

    /// Takes a waiting server out of the app, with everything the app holds for it in memory.
    /// Its services, still open, and its address.
    pub(super) fn take_server(
        &mut self,
        id: &ServerId,
        cx: &mut Context<Self>,
    ) -> Option<(Option<Rc<Services>>, Option<String>)> {
        let index = self.seat(id, cx)?;
        let seat = self.several.parked.remove(index);
        let services = seat.server_root.read(cx).services.clone();
        let url = seat.server.map(|(url, _)| url);
        // Its notifications come down and its files leave memory.
        seat.server_root.update(cx, |server, cx| {
            server.clear_files();
            server.end_session(cx);
        });
        self.medias.borrow_mut().retain(|media| media.server != *id);
        self.several
            .heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(known, _)| known != id);
        self.several.rooms.remove(id);
        if self.several.call_of.as_ref() == Some(id) {
            self.several.call_of = None;
        }
        self.several.order.retain(|known| known != id);
        self.several.listed.retain(|entry| entry.id != *id);
        self.several.pins.retain(|pin| pin.server != *id);
        self.several.inbox.forget(id);
        self.stop_ring_unless_one_rings(cx);
        Some((services, url))
    }

    /// The ring sounds while a server with notifications on has a call ringing.
    pub(super) fn stop_ring_unless_one_rings(&self, cx: &App) {
        let rings = self
            .cores(cx)
            .iter()
            .any(|(id, core)| !self.is_quiet(id, cx) && core.incoming_call().is_some());
        if !rings && let Some(sounds) = self.inbox.sounds() {
            sounds.stop_ring();
        }
    }

    /// The server on screen signed in: its entry, as it is being saved, is one a link from
    /// outside can be for.
    pub(super) fn note_signed_in(&mut self, cx: &App) {
        let id = self.server_id(cx);
        let Some(url) = self.services(cx).and_then(|s| s.backend.server_url()) else {
            return;
        };
        if self.pending_add() == Some(&id) || self.several.removing.as_ref() == Some(&id) {
            return;
        }
        match self.several.listed.iter_mut().find(|entry| entry.id == id) {
            Some(known) => known.url = url,
            None => self.note_added(super::manage::entry_of(id, url, None)),
        }
    }

    /// Back to one server: what showed them all together shows the one there is.
    pub(super) fn leave_several(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.several.pins.clear();
        self.several.new_message = None;
        self.opens_servers.set(false);
        if let Some(core) = self.core(cx) {
            core.set_call_elsewhere(None);
        }
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| shell.set_servers(None, cx));
        }
        if let Some(list) = self.server_root.read(cx).inbox.inbox.clone() {
            list.update(cx, |list, cx| list.set_servers(None, cx));
        }
        if let Some(panel) = self.u9.friends_panel() {
            panel.update(cx, |panel, cx| panel.set_one_server(cx));
            self.u9_feed_friends(cx);
        }
        if let Some(screen) = self.account_settings() {
            screen.update(cx, |screen, cx| {
                screen
                    .appearance()
                    .update(cx, |page, cx| page.set_note(None, cx));
                screen.set_servers(None, cx)
            });
        }
        self.server_root.update(cx, |server, cx| {
            server.refresh_inbox(cx);
            server.refresh_badge(cx);
        });
        self.refresh_appearance(cx);
        self.refresh_dictionary(cx);
        self.refresh_stage(cx);
        self.refresh_server_menu(cx);
        window.refresh();
    }

    /// Restores a waiting server's session, again after each try that can't reach it.
    fn restore_parked(&mut self, id: &ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.seat(id, cx) else {
            return;
        };
        let seat = &self.several.parked[index];
        let Some((url, _)) = seat.server.clone() else {
            return;
        };
        let Some(services) = seat.server_root.read(cx).services.clone() else {
            return;
        };
        let (core, exec) = (services.core.clone(), services.exec.clone());
        let id = id.clone();
        self.several.parked[index].restore = Restore::Running;
        let task = cx.spawn_in(window, async move |this, cx| {
            let mut failures = 0u32;
            loop {
                let (core, url) = (core.clone(), url.clone());
                let Ok(outcome) = cx.update(|_, cx| {
                    exec.task(cx, async move { Ok(core.restore_session(url).await) })
                }) else {
                    return;
                };
                let Ok(outcome) = outcome.await else {
                    return;
                };
                let again = match &outcome {
                    Ok(RestoreOutcome::Unreachable { error }) => {
                        failures += 1;
                        Some(retry_delay(failures, error.retry_after_ms))
                    }
                    _ => None,
                };
                let applied = this.update_in(cx, |this, window, cx| {
                    this.parked_restored(&id, outcome, window, cx)
                });
                let (Ok(()), Some(delay)) = (applied, again) else {
                    return;
                };
                cx.background_executor().timer(delay).await;
            }
        });
        self.several.parked[index].restoring = Some(task);
    }

    fn parked_restored(
        &mut self,
        id: &ServerId,
        outcome: Result<RestoreOutcome, CoreError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.seat(id, cx) else {
            return;
        };
        let url = self.several.parked[index]
            .server
            .as_ref()
            .map(|(url, _)| url.clone())
            .unwrap_or_default();
        self.several.parked[index].restore = match outcome {
            Ok(RestoreOutcome::Unreachable { error }) => Restore::Unreachable { url, error },
            Ok(RestoreOutcome::TooOld { url, name }) => Restore::TooOld { url, name },
            Ok(_) => Restore::Idle,
            Err(error) => {
                log::warn!("restoring another server's session: {error}");
                Restore::Idle
            }
        };
        self.fall_back(window, cx);
        self.push_servers_view(cx);
        cx.notify();
    }

    /// At start, once: the server on screen can't be reached and another is signed in.
    pub(super) fn fall_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.several.fell_back || !matches!(self.restore, Restore::Unreachable { .. }) {
            return;
        }
        let ready = self.several.parked.iter().find_map(|seat| {
            let server = seat.server_root.read(cx);
            matches!(server.core()?.session(), SessionState::SignedIn { .. })
                .then(|| server.id.clone())
        });
        if let Some(ready) = ready {
            self.several.fell_back = true;
            self.show_server(&ready, window, cx);
        }
    }

    /// Puts another server on screen. Each keeps its place. `false` when there is no such
    /// server.
    pub fn show_server(
        &mut self,
        id: &ServerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if *id == self.server_id(cx) {
            // Something of this server was asked for: an add in front of it is given up.
            if self.several.adding.is_some() {
                self.leaving_add(id, cx);
                cx.notify();
            }
            return true;
        }
        if self.seat(id, cx).is_none() {
            return false;
        }
        // Leaving: nothing of this one plays, is read or is typed at from off screen.
        self.server_root
            .update(cx, |server, cx| server.close_entrance_sound(cx));
        // A key or a password half typed for it goes.
        if let Some(screens) = (self.server_root.read(cx).e2ee.as_ref()).map(|e| e.screens.clone())
        {
            screens.update(cx, |screens, cx| screens.close_dialogs(cx));
        }
        // Here too: a server removed in this same update is no longer heard when it says so.
        self.stop_playing_preview();
        if let Some(pane) = self.pane(cx) {
            pane.update(cx, |pane, cx| {
                pane.hide(Hidden::Covered, cx);
                pane.set_focused(false, cx);
            });
        }
        if let Some(core) = self.core(cx) {
            core.set_focused(false);
        }
        self.ptt_release(cx);
        self.stop_mic_test(cx);
        self.stop_camera_test(cx);
        if let Some(players) = &self.players {
            players.stop_all(cx);
        }
        self.close_viewer(Some(window), cx);
        self.share = None;
        self.more_open = false;
        let was_restoring = self.restore != Restore::Idle;
        if was_restoring {
            self.startup.retry.cancel();
            if let Some(core) = self.core(cx) {
                core.cancel_restore();
            }
        }
        let left = self.server_id(cx);
        // Found now: an add given up on the way may have moved it.
        let Some(index) = self.seat(id, cx) else {
            return false;
        };
        self.swap_seat(index);
        // The arriving server's tries: the screen for waiting takes them over, below. Dropped
        // before the slot gets the leaving server's.
        self.several.parked[index].restoring = None;
        if was_restoring {
            self.several.parked[index].restore = Restore::Idle;
            self.restore_parked(&left, window, cx);
        }
        // Arriving.
        if let Some(media) = self.media(cx)
            && cx.has_global::<semaphore_ui::kit::AvatarImages>()
        {
            cx.global_mut::<semaphore_ui::kit::AvatarImages>().server = media.server.clone();
        }
        let active = window.is_window_active();
        if let Some(core) = self.core(cx) {
            core.set_focused(active);
        }
        if let Some(pane) = self.pane(cx) {
            pane.update(cx, |pane, cx| pane.set_focused(active, cx));
        }
        if let Some((url, _)) = self.server.clone() {
            // Still waiting for its server: the screen for that takes over the tries.
            if self.restore != Restore::Idle {
                self.restore = Restore::Idle;
                self.restore_session(url.clone(), window, cx);
            }
            // Nothing of a server being added is written until it is signed in.
            if self.pending_add() != Some(id) {
                self.record_server(Some(url), cx);
            }
        }
        self.leaving_add(id, cx);
        self.reconcile(window, cx);
        self.refresh_appearance(cx);
        self.refresh_dictionary(cx);
        self.refresh_stage(cx);
        self.route_pending_link(cx);
        self.catch_up_navigation(window, cx);
        // Already on Settings there: nothing navigated, and the device's settings may have
        // changed on another server's screen.
        if matches!(self.current_route(cx), Some(Route::Settings { .. })) {
            self.refresh_device_tabs(window, cx);
        }
        self.push_servers_view(cx);
        cx.notify();
        true
    }

    /// Its shell went somewhere while it waited (an answer to something asked before the
    /// switch): the rest of the app follows now.
    fn catch_up_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let away = self
            .server_root
            .update(cx, |server, _| std::mem::take(&mut server.navigated_away));
        if let Some(shell) = self.shell.clone().filter(|_| away) {
            let route = shell.read(cx).nav().current().clone();
            self.on_shell_event(&shell, &ShellEvent::Navigated(route), window, cx);
        }
    }

    /// A waiting server's shell went somewhere.
    pub(super) fn note_navigated_away(
        &mut self,
        shell: &Entity<semaphore_ui::Shell>,
        cx: &mut App,
    ) {
        for seat in &self.several.parked {
            if seat.shell.as_ref() == Some(shell) {
                seat.server_root
                    .update(cx, |server, _| server.navigated_away = true);
            }
        }
    }

    fn swap_seat(&mut self, index: usize) {
        use std::mem::swap;
        let seat = &mut self.several.parked[index];
        swap(&mut self.server_root, &mut seat.server_root);
        swap(&mut self.server, &mut seat.server);
        swap(&mut self.volumes_of, &mut seat.volumes_of);
        swap(&mut self.auth, &mut seat.auth);
        swap(&mut self.shell, &mut seat.shell);
        swap(&mut self.shown, &mut seat.shown);
        swap(&mut self.landed, &mut seat.landed);
        swap(&mut self.restore, &mut seat.restore);
        swap(&mut self.startup.retry, &mut seat.retry);
        swap(&mut self.remembered, &mut seat.remembered);
        swap(&mut self.server_info, &mut seat.server_info);
        swap(&mut self.players, &mut seat.players);
        swap(&mut self.account, &mut seat.account);
        swap(&mut self.onboarding, &mut seat.onboarding);
        swap(&mut self.u9, &mut seat.u9);
        swap(&mut self.server_change, &mut seat.server_change);
    }

    /// Every server's stack, the one on screen first.
    pub(super) fn server_roots(&self) -> impl Iterator<Item = &Entity<ServerRoot>> {
        std::iter::once(&self.server_root)
            .chain(self.several.parked.iter().map(|seat| &seat.server_root))
    }

    /// Runs what reads and writes "the server's" fields for `id`, on screen or waiting; nothing
    /// if it is gone. Nothing that draws belongs in `run`.
    pub(super) fn with_server(
        &mut self,
        id: &ServerId,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        match self.seat(id, cx) {
            Some(index) => {
                self.swap_seat(index);
                run(self, cx);
                self.swap_seat(index);
            }
            None if *id == self.server_id(cx) => run(self, cx),
            None => {}
        }
    }

    /// Core's event from any server.
    pub(super) fn on_server_core(
        &mut self,
        id: &ServerId,
        event: &CoreEvent,
        cx: &mut Context<Self>,
    ) {
        if self.has_several()
            && let CoreEvent::ViewChanged {
                view: ViewKey::Voice,
            } = event
        {
            self.follow_call(id, cx);
        }
        if let CoreEvent::ViewChanged {
            view: ViewKey::E2ee,
        } = event
        {
            self.e2ee_on_core(id, cx);
        }
        if *id == self.server_id(cx) {
            self.on_core(event, cx);
        } else {
            self.on_parked_core(id, event, cx);
        }
        if self.has_several() {
            self.after_server_event(id, event, cx);
        }
    }

    fn on_parked_core(&mut self, id: &ServerId, event: &CoreEvent, cx: &mut Context<Self>) {
        // A clip or a send of this server may be what a quit is asking about.
        self.settle_quit_question(cx);
        match event {
            CoreEvent::ViewChanged {
                view: ViewKey::Appearance,
            } if *id == self.look_server(cx) => self.refresh_appearance(cx),
            CoreEvent::Notify { notification } => {
                if let Some(sound) = notification.sound
                    && !self.is_quiet(id, cx)
                {
                    self.play(sound);
                }
            }
            CoreEvent::NotificationSound { sound } if !self.is_quiet(id, cx) => self.play(*sound),
            CoreEvent::ViewChanged {
                view: ViewKey::Voice,
            } => {
                self.with_server(id, cx, |this, cx| this.remember_call(cx));
                self.refresh_stage(cx);
            }
            CoreEvent::ViewChanged {
                view: ViewKey::Session,
            } => self.with_server(id, cx, Self::parked_session),
            CoreEvent::ConnectionChanged {
                state: ConnectionState::Connected,
            } => crate::files::store().retry_failed(),
            _ => {}
        }
        // Rings, call sounds and the call's state; the server's own notices.
        self.with_server(id, cx, |this, cx| {
            this.calls_on_core(event, cx);
            this.server_root
                .update(cx, |server, cx| server.manage_on_core(event, cx));
        });
        cx.notify();
    }

    /// A waiting server's session ended: what is its own goes now; its screens are rebuilt when
    /// it is next shown. Nothing of another server's is touched.
    fn parked_session(&mut self, cx: &mut Context<Self>) {
        let Some(services) = self.services(cx) else {
            return;
        };
        let (core, data_dir, id) = (
            services.core.clone(),
            services.data_dir.clone(),
            self.server_id(cx),
        );
        // One being removed keeps its mark until the removal is done.
        if self.several.removing.as_ref() == Some(&id) {
            return;
        }
        if core.session() == SessionState::SignedOut && core.last_sign_out().is_some() {
            self.cancel_downloads(Some(&id), cx);
            self.forget_call(cx);
            self.server_root.update(cx, |server, cx| {
                server.clear_files();
                server.end_session(cx);
            });
        }
        self.list_job(
            move || servers::record_entry_session(&data_dir, &core, &id),
            cx,
        );
    }

    /// What several servers' events change between them.
    fn after_server_event(&mut self, id: &ServerId, event: &CoreEvent, cx: &mut Context<Self>) {
        let CoreEvent::ViewChanged { view } = event else {
            if matches!(event, CoreEvent::ConnectionChanged { .. }) {
                self.push_servers_view(cx);
            }
            return;
        };
        match view {
            ViewKey::Voice => self.say_call_elsewhere(cx),
            ViewKey::Communities => {
                self.save_communities(id, cx);
                self.push_servers_view(cx);
            }
            ViewKey::Session => {
                // The server the app takes its colors from may be another one now.
                self.refresh_appearance(cx);
                self.push_servers_view(cx);
            }
            ViewKey::Badge => self.push_servers_view(cx),
            ViewKey::DirectMessages | ViewKey::Notifications => self.mark_stale(
                Stale {
                    inbox: true,
                    ..Stale::default()
                },
                cx,
            ),
            ViewKey::Friends => self.mark_stale(
                Stale {
                    inbox: true,
                    friends: true,
                    ..Stale::default()
                },
                cx,
            ),
            _ => {}
        }
    }

    /// Tells every other core that the call is on a server, so that joining says it leaves that
    /// one and a ring says so too.
    pub(super) fn say_call_elsewhere(&mut self, cx: &mut Context<Self>) {
        let cores = self.cores(cx);
        let holder = cores
            .iter()
            .find(|(_, core)| core.voice().room.is_some())
            .map(|(id, _)| id.clone());
        for (id, core) in cores {
            let name = holder
                .as_ref()
                .filter(|holder| **holder != id)
                .map(|holder| self.server_name(holder, cx));
            core.set_call_elsewhere(name);
        }
        self.push_servers_view(cx);
    }

    fn save_communities(&mut self, id: &ServerId, cx: &mut Context<Self>) {
        let Some((_, core)) = self.cores(cx).into_iter().find(|(known, _)| known == id) else {
            return;
        };
        if core.load_state(ViewKey::Communities) != LoadState::Ready {
            return;
        }
        let communities: Vec<SavedCommunity> = core
            .communities()
            .into_iter()
            .map(|row| SavedCommunity {
                id: row.id,
                name: row.name,
                extra: Default::default(),
            })
            .collect();
        let Some(entry) = self.several.listed.iter_mut().find(|entry| entry.id == *id) else {
            return;
        };
        if entry.communities == communities {
            return;
        }
        entry.communities = communities.clone();
        let Some(services) = self.services(cx) else {
            return;
        };
        let (data_dir, id) = (services.data_dir.clone(), id.clone());
        self.list_job(
            move || servers::record_communities(&data_dir, &id, communities),
            cx,
        );
    }

    /// Reads the list once, with the servers opened from it.
    pub(super) fn read_server_list(&mut self, data_dir: &std::path::Path, cx: &mut Context<Self>) {
        let list = ServerList::load(data_dir, servers::read_last_server(data_dir).as_deref());
        let open: Vec<ServerId> = self.cores(cx).into_iter().map(|(id, _)| id).collect();
        self.several.order = list
            .servers
            .iter()
            .map(|entry| entry.id.clone())
            .filter(|id| open.contains(id))
            .collect();
        self.several.pins = list.pins.clone();
        // One still being removed is kept in the file, and isn't a server of the app's.
        self.several.listed = list.servers;
        self.several.listed.retain(|entry| !entry.removing);
    }

    /// The server whose appearance themes the app: the first in the list's order that is
    /// signed in.
    pub(super) fn look_server(&self, cx: &App) -> ServerId {
        if !self.has_several() {
            return self.server_id(cx);
        }
        self.several
            .order
            .iter()
            .find(|id| self.signed_in_core(id, cx).is_some())
            .cloned()
            .unwrap_or_else(|| self.server_id(cx))
    }

    pub(super) fn look_core(&self, cx: &App) -> Option<Arc<Core>> {
        self.server_root_of(&self.look_server(cx), cx)?
            .read(cx)
            .core()
    }

    /// How a server is, and who is signed in (or was, while it is restored) there.
    fn server_state(&self, id: &ServerId, core: &Core, cx: &App) -> (ServerState, Option<String>) {
        if let SessionState::SignedIn { me } = core.session() {
            let state = match core.connection() {
                ConnectionState::Connected => ServerState::Online,
                _ => ServerState::Offline,
            };
            return (state, Some(me.username));
        }
        // A saved session still being restored isn't signed out.
        let saved = self
            .several
            .listed
            .iter()
            .find(|entry| entry.id == *id)
            .and_then(|entry| entry.account.as_ref())
            .filter(|_| core.last_sign_out().is_none())
            .map(|account| account.username.clone());
        if matches!(self.restore_of(id, cx), Some(Restore::TooOld { .. })) {
            return (ServerState::TooOld, saved);
        }
        match saved {
            Some(username) => (ServerState::Offline, Some(username)),
            None => (ServerState::SignedOut, None),
        }
    }

    /// Where restoring a server's saved session stands.
    pub(super) fn restore_of(&self, id: &ServerId, cx: &App) -> Option<&Restore> {
        if *id == self.server_id(cx) {
            return Some(&self.restore);
        }
        let index = self.seat(id, cx)?;
        Some(&self.several.parked[index].restore)
    }

    /// This device's notification switch for a server is off.
    pub(super) fn is_quiet(&self, id: &ServerId, cx: &App) -> bool {
        self.server_root_of(id, cx)
            .is_some_and(|server| server.read(cx).quiet)
    }

    /// The pins the dock shows: the saved ones, or before any was changed each server's first.
    fn pins(&self, cx: &App) -> Vec<Pin> {
        if !self.several.pins.is_empty() {
            return self.several.pins.clone();
        }
        let mut pins: Vec<Pin> = self
            .server_communities(cx)
            .into_iter()
            .flat_map(|(server, _, _)| default_pins(&server.server.id, &server.communities))
            .collect();
        pins.truncate(merge::DOCK_PINS);
        pins
    }

    fn save_pins(&mut self, pins: Vec<Pin>, cx: &mut Context<Self>) {
        self.several.pins = pins.clone();
        if let Some(services) = self.services(cx) {
            let data_dir = services.data_dir.clone();
            self.list_job(move || servers::record_pins(&data_dir, pins), cx);
        }
        self.push_servers_view(cx);
    }

    /// The community menu's "Pin to dock" and "Unpin from dock", for the server on screen.
    pub(super) fn pin_community(&mut self, community_id: &str, pin: bool, cx: &mut Context<Self>) {
        let server = self.server_id(cx);
        let mut pins = self.pins(cx);
        let held = pins
            .iter()
            .position(|held| held.server == server && held.community_id == community_id);
        match (held, pin) {
            (Some(index), false) => {
                pins.remove(index);
            }
            (None, true) => {
                if pins.len() >= merge::DOCK_PINS {
                    let message = format!(
                        "The dock holds {} communities. Unpin one first.",
                        merge::DOCK_PINS
                    );
                    self.toasts()
                        .show(semaphore_ui::kit::ToastRequest::new(message), cx);
                    return;
                }
                pins.push(Pin {
                    server,
                    community_id: community_id.to_owned(),
                    extra: Default::default(),
                });
            }
            _ => return,
        }
        self.save_pins(pins, cx);
    }

    /// A pin dragged onto another takes its place. Both are named as the dock keys them.
    pub(super) fn move_pin(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        let mut pins = self.pins(cx);
        let at = |pins: &[Pin], key: &str| {
            pins.iter()
                .position(|pin| servers::scoped_tag(&pin.server, &pin.community_id) == key)
        };
        let (Some(from), Some(to)) = (at(&pins, from), at(&pins, to)) else {
            return;
        };
        if from == to {
            return;
        }
        let pin = pins.remove(from);
        pins.insert(to, pin);
        self.save_pins(pins, cx);
    }

    /// With one server, what its menu in "All" says.
    pub(super) fn refresh_server_menu(&mut self, cx: &mut Context<Self>) {
        let Some(shell) = self.shell.clone() else {
            return;
        };
        let server = self.server_root.read(cx);
        let menu = (server.id.clone(), !server.quiet);
        shell.update(cx, |shell, cx| shell.set_server_menu(menu, cx));
    }

    /// Every server as the dock and "All" need it, in the list's order.
    pub(super) fn server_communities(
        &self,
        cx: &App,
    ) -> Vec<(ServerCommunities, usize, Option<Arc<Core>>)> {
        let cores = self.cores(cx);
        self.several
            .order
            .iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let (_, core) = cores.iter().find(|(known, _)| known == id)?;
                let entry = self.several.listed.iter().find(|entry| entry.id == *id);
                let (state, username) = self.server_state(id, core, cx);
                let ready = core.load_state(ViewKey::Communities) == LoadState::Ready;
                let communities = if ready {
                    core.communities()
                } else {
                    entry
                        .filter(|_| state != ServerState::SignedOut)
                        .map(|entry| {
                            entry
                                .communities
                                .iter()
                                .map(|saved| semaphore_core::model::CommunityRow {
                                    id: saved.id.clone(),
                                    name: saved.name.clone(),
                                    avatar_file_id: None,
                                    unread_count: 0,
                                    mention_count: 0,
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                };
                let server = ServerCommunities {
                    server: ServerStatus {
                        id: id.clone(),
                        name: self.server_name(id, cx),
                        state,
                        notifications: !self.is_quiet(id, cx),
                    },
                    username,
                    communities,
                };
                Some((server, index, Some(core.clone())))
            })
            .collect()
    }

    /// The dock and "All" as the models have them; `None` with one server.
    pub(super) fn servers_view(&self, cx: &App) -> Option<ServersView> {
        if !self.has_several() {
            return None;
        }
        let in_call = self
            .call_core(cx)
            .and_then(|core| match core.voice().room? {
                semaphore_core::model::VoiceRoom::Channel { community_id, .. } => {
                    Some((self.call_server(cx), community_id))
                }
                semaphore_core::model::VoiceRoom::Dm { .. } => None,
            });
        let gathered = self.server_communities(cx);
        let unread = self.combined_unread(cx);
        let inbox_count = unread.direct_messages.saturating_add(unread.mentions);
        let marks: Vec<(ServerId, ServerMark)> = gathered
            .iter()
            .map(|(server, index, _)| {
                let mark = ServerMark {
                    name: server.server.name.clone().into(),
                    index: *index,
                };
                (server.server.id.clone(), mark)
            })
            .collect();
        let mark = |id: &ServerId| {
            marks
                .iter()
                .find(|(known, _)| known == id)
                .map(|(_, mark)| mark.clone())
        };
        let servers: Vec<ServerCommunities> =
            gathered.into_iter().map(|(server, _, _)| server).collect();
        let pins = self.pins(cx);
        let dock = dock_model(&pins, &servers, merge::DOCK_PINS);
        let pins = dock
            .pins
            .into_iter()
            .filter_map(|entry| {
                let reconnecting = servers.iter().any(|server| {
                    server.server.id == entry.server
                        && matches!(
                            server.server.state,
                            ServerState::Offline | ServerState::TooOld
                        )
                });
                Some(DockPin {
                    mark: mark(&entry.server)?,
                    server: entry.server,
                    community: DockCommunity {
                        id: entry.community.id,
                        name: entry.community.name,
                        file: entry.community.avatar_file_id,
                        mentions: entry.community.mention_count,
                        new_messages: entry.community.unread_count > 0,
                    },
                    reconnecting,
                })
            })
            .collect();
        let groups = all_sheet_model(&servers)
            .into_iter()
            .filter_map(|group| {
                Some(SheetGroup {
                    mark: mark(&group.server)?,
                    notifications: !self.is_quiet(&group.server, cx),
                    communities: group
                        .communities
                        .into_iter()
                        .map(|row| SheetCommunity {
                            in_your_call: in_call.as_ref().is_some_and(|(server, id)| {
                                *server == group.server && id.as_deref() == Some(row.id.as_str())
                            }),
                            id: row.id,
                            name: row.name,
                            file: row.avatar_file_id,
                            mentions: row.mention_count,
                            new_messages: row.unread_count > 0,
                        })
                        .collect(),
                    signed_out: self.signed_in_core(&group.server, cx).is_none()
                        && group.state_label.as_deref() == ServerState::SignedOut.label(),
                    server: group.server,
                    username: group.username,
                    state: group.state_label,
                })
            })
            .collect();
        Some(ServersView {
            pins,
            rest: DockRest {
                mentions: dock.rest_mentions,
                unread: dock.rest_unread,
            },
            inbox_count,
            groups,
        })
    }

    /// Something about the servers changed: the screens that show them all are rebuilt on the
    /// next frame. What must not wait for one (a dialog of a signed-out server, the badge) is
    /// done at once.
    pub(super) fn push_servers_view(&mut self, cx: &mut Context<Self>) {
        if !self.has_several() {
            return;
        }
        self.end_new_message(cx);
        self.refresh_badge(cx);
        self.mark_stale(Stale::ALL, cx);
    }

    /// Rebuilds `parts` on the next frame, once however many events ask before it.
    pub(super) fn mark_stale(&mut self, parts: Stale, cx: &mut Context<Self>) {
        if !self.has_several() {
            return;
        }
        let stale = &mut self.several.stale;
        let asked = stale.any();
        stale.servers |= parts.servers;
        stale.inbox |= parts.inbox;
        stale.friends |= parts.friends;
        stale.settings |= parts.settings;
        cx.notify();
        if asked {
            return;
        }
        let (window, root) = (self.window, cx.weak_entity());
        // Deferred: this may run inside the window's own update.
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, _| {
                    window.on_next_frame(move |_, cx| {
                        root.update(cx, |root, cx| root.build_stale(cx)).ok();
                    });
                })
                .ok();
        });
    }

    /// Those of the stale parts that are on screen. The others are built when they are opened.
    fn build_stale(&mut self, cx: &mut Context<Self>) {
        let stale = std::mem::take(&mut self.several.stale);
        if stale.servers {
            let view = self.servers_view(cx).map(Rc::new);
            if let Some(shell) = self.shell.clone() {
                #[cfg(test)]
                {
                    self.several.built.servers += 1;
                }
                shell.update(cx, |shell, cx| shell.set_servers(view, cx));
            }
        }
        if stale.inbox {
            self.push_inbox(cx);
        }
        let route = self.current_route(cx);
        if stale.friends && route == Some(Route::Friends) {
            self.u9_feed_friends(cx);
        }
        if stale.settings && matches!(route, Some(Route::Settings { .. })) {
            self.push_settings_servers(cx);
        }
    }

    pub(super) fn current_route(&self, cx: &App) -> Option<Route> {
        let shell = self.shell.as_ref()?;
        Some(shell.read(cx).nav().current().clone())
    }

    /// The window and tray badge: every server's together, but those with notifications off.
    pub(super) fn refresh_badge(&self, cx: &App) {
        let count = self.combined_unread(cx).total;
        #[cfg(test)]
        self.several.built.badges.borrow_mut().push(count);
        if let Some(tray) = cx
            .try_global::<crate::desktop::DesktopShell>()
            .and_then(|shell| shell.tray())
        {
            let _ = tray.set_unread(count);
        }
    }

    /// Another server's community: shows that server, then the community.
    pub fn open_server_community(
        &mut self,
        id: &ServerId,
        community_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.seat(id, cx).is_none() {
            return;
        }
        // Its screens first land on their own community; this one was asked for.
        if !self.show_from_list(id, window, cx) {
            return;
        }
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| {
                shell.navigate(Route::Community { community_id }, cx)
            });
        }
    }

    /// A waiting server not reached yet: it has no screen but the one that retries.
    pub(super) fn waits_unreached(&self, id: &ServerId, cx: &App) -> bool {
        self.seat(id, cx).is_some_and(|index| {
            let seat = &self.several.parked[index];
            seat.shell.is_none() && seat.restore != Restore::Idle
        })
    }

    /// The server a waiting notification is for, shown.
    pub(super) fn show_notification_server(
        &mut self,
        tag: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, _)) = servers::split_tag(tag) {
            self.show_server(&id, window, cx);
        }
    }

    /// Every server's core hears what the OS said.
    pub(super) fn every_core_hears(&self, event: OsEvent, cx: &App) {
        for server in std::iter::once(&self.server_root)
            .chain(self.several.parked.iter().map(|seat| &seat.server_root))
        {
            let Some(services) = server.read(cx).services.clone() else {
                continue;
            };
            let core = services.core.clone();
            services
                .exec
                .fire(async move { apply_os_event(&core, event) });
        }
    }

    /// Ends every server's core and socket, then the runtime they share.
    pub(super) fn shut_servers_down(&self, cx: &App) {
        let all: Vec<Rc<Services>> = std::iter::once(&self.server_root)
            .chain(self.several.parked.iter().map(|seat| &seat.server_root))
            .filter_map(|server| server.read(cx).services.clone())
            .collect();
        for services in &all {
            services.leave_call();
        }
        for services in &all {
            services.close();
        }
        if let Some(services) = all.first() {
            services.stop();
        }
    }

    /// The other signed-in server to go back to from a screen with no dock.
    pub(super) fn way_back(&self, cx: &App) -> Option<(ServerId, String)> {
        if self.shell.is_some() {
            return None;
        }
        self.several.parked.iter().find_map(|seat| {
            let server = seat.server_root.read(cx);
            if !matches!(server.core()?.session(), SessionState::SignedIn { .. }) {
                return None;
            }
            let id = server.id.clone();
            let name = self.server_name(&id, cx);
            Some((id, name))
        })
    }

    /// Where a link from outside or in a message goes, with several servers: the server it
    /// names, shown.
    pub(super) fn server_for_link(
        &self,
        source: servers::LinkSource<'_>,
        raw: &str,
        cx: &App,
    ) -> servers::LinkRoute {
        let entries: Vec<servers::ServerEntry> = self
            .several
            .listed
            .iter()
            .filter(|entry| self.several.order.contains(&entry.id))
            .cloned()
            .collect();
        let cores = self.cores(cx);
        let loaded = |id: &ServerId, link: &AppLink| {
            cores
                .iter()
                .find(|(known, _)| known == id)
                .is_some_and(|(_, core)| has_loaded(core, link))
        };
        servers::route_link(&entries, Some(&self.server_id(cx)), source, loaded, raw)
    }
}

/// Core's events, a batch per wake, onto the bus every view listens to.
pub(super) fn pump_events(
    server: ServerId,
    events: async_channel::Receiver<CoreEvent>,
    cx: &mut Context<AppRoot>,
) {
    cx.spawn(async move |_, cx| {
        while let Ok(first) = events.recv().await {
            let mut batch = vec![first];
            while let Ok(event) = events.try_recv() {
                batch.push(event);
            }
            cx.update(|cx| {
                for event in &batch {
                    emit_core_event(&server, event, cx);
                }
            });
        }
    })
    .detach();
}

/// Whether this server has what the link names.
fn has_loaded(core: &Core, link: &AppLink) -> bool {
    let community = |wanted: &str| core.communities().iter().any(|row| row.id == wanted);
    match link {
        AppLink::Community { community_id } | AppLink::Channel { community_id, .. } => {
            community(community_id)
        }
        AppLink::Dm { dm_group_id } => core.dm(dm_group_id.clone()).is_some(),
        _ => false,
    }
}

/// Opens a web link: one to another server of the list shows that server, anything else goes to
/// the browser as ever.
pub(super) fn link_opener(
    root: WeakEntity<AppRoot>,
    several: Rc<std::cell::Cell<bool>>,
    browser: OpenUrl,
) -> OpenUrl {
    Rc::new(move |url: &str, cx: &mut App| {
        if !several.get() {
            return browser(url, cx);
        }
        // Later: the root may be in the middle of an update here.
        let (root, browser, url) = (root.clone(), browser.clone(), url.to_owned());
        cx.defer(move |cx| {
            let handled = root.upgrade().is_some_and(|root| {
                let window = root.read(cx).window;
                window
                    .update(cx, |_, window, cx| {
                        root.update(cx, |root, cx| root.open_web_link(&url, window, cx))
                    })
                    .unwrap_or(false)
            });
            if !handled {
                browser(&url, cx);
            }
        });
    })
}

impl AppRoot {
    /// A link in a message to something on another server: shown there.
    fn open_web_link(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let on_screen = self.server_id(cx);
        let route = self.server_for_link(servers::LinkSource::InMessage(&on_screen), url, cx);
        let servers::LinkRoute::Open { server, link } = route else {
            return false;
        };
        if server == on_screen {
            return false;
        }
        let route = match link {
            AppLink::Community { community_id } => Route::Community { community_id },
            AppLink::Channel {
                community_id,
                channel_id,
            } => Route::Channel {
                community_id,
                channel_id,
            },
            AppLink::Dm { dm_group_id } => Route::DirectMessage { dm_group_id },
            AppLink::DmInbox => Route::Home,
            AppLink::Message {
                link,
                thread_parent_id,
            } => {
                if !self.show_server(&server, window, cx) {
                    return false;
                }
                self.server_root.update(cx, |server, cx| {
                    server.open_message_link(link, thread_parent_id, window, cx)
                });
                return true;
            }
            AppLink::Invite { invite_code } => {
                if !self.show_server(&server, window, cx) {
                    return false;
                }
                self.open_link(DeepLink::Invite { invite_code }, cx);
                return true;
            }
            AppLink::ResetPassword { .. } => return false,
        };
        if !self.show_server(&server, window, cx) {
            return false;
        }
        self.navigate(route, cx);
        true
    }

    /// A `semaphore://` link from outside, with the address as it came: with several servers it
    /// goes to the one that has what it names.
    pub(crate) fn open_outside_link(
        &mut self,
        raw: &str,
        link: DeepLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A link can bring a question of its own: it waits for the removal under way.
        if self.several.removing.is_some() {
            self.several.held_link = Some((raw.to_owned(), link));
            return;
        }
        if self.has_several() {
            match self.server_for_link(servers::LinkSource::Outside, raw, cx) {
                servers::LinkRoute::Open { server, .. } => {
                    self.show_server(&server, window, cx);
                }
                servers::LinkRoute::Ask { servers, .. } => {
                    self.open_choose_server(link, servers, window, cx);
                    return;
                }
                _ => {}
            }
        }
        // For the server on screen. A server still being added takes no link from outside.
        let on_screen = self.server_id(cx);
        if self.pending_add() == Some(&on_screen) {
            return;
        }
        self.leaving_add(&on_screen, cx);
        self.open_link(link, cx);
    }
}
