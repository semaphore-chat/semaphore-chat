//! The account's screens that belong to one server (#1575): the profile card, page and edit form,
//! the sessions list, Home with its invite card, creating a community, and the new sign-in banner.

use super::AppRoot;
use super::account::ProfileFrom;
use super::server_root::{ServerEvent, ServerRoot};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    AdminPage, ChannelKind, DraftFile, InstanceInviteDraft, LoadState, ProfileView, SessionState,
    ShowCodeStep, ViewKey,
};
use semaphore_core::platform::CoreError;
use semaphore_core::{Core, CoreEvent};
use semaphore_ui::home::{
    CreateCommunityEvent, CreateCommunityForm, HomeData, HomeEvent, HomeMention, HomeScreen,
    HomeVoiceChannel, INVITE_DAYS, INVITE_USES, InviteCardModel, InviteCommunity, InviteEvent,
    InviteNotice, NOTICE_COPY_FAILED, NOTICE_COPY_FAILED_AFTER_CREATE, NOTICE_CREATE_FAILED,
    Section, ZeroCommunityGate, quick_invite_targets,
};
use semaphore_ui::kit::{Alert, Button, Severity, ToastRequest};
use semaphore_ui::nav::Route;
use semaphore_ui::profile::{
    FriendAction, ProfileActions, ProfileEditEvent, ProfileEditForm, ProfileEvent, ProfileMember,
    ProfileModal, ProfilePage, ProfileRole,
};
use semaphore_ui::settings::{SessionsEvent, SessionsSettings, SettingsTab, ShowCodeEvent};
use semaphore_ui::theme::SemTheme as _;
use std::sync::Arc;

/// The invite card's notices' subject: one at a time, a newer one replaces the last.
pub(super) const INVITE_NOTICE: &str = "home-invite-notice";
const SHOW_CODE_TOAST: &str = "show-code";

/// This session's account screens for the server.
#[derive(Default)]
pub(super) struct ServerAccount {
    modal: Option<Entity<ProfileModal>>,
    /// The community the profile card was opened in, for its roles and "Member since".
    modal_community: Option<String>,
    page: Option<Entity<ProfilePage>>,
    edit: Option<Entity<ProfileEditForm>>,
    /// The settings page's sessions tab; the page itself is the app's.
    sessions: Option<Entity<SessionsSettings>>,
    home: Option<Entity<HomeScreen>>,
    gate: Option<Entity<ZeroCommunityGate>>,
    /// Home's invite card: its part (in flight, the last code, the notice), while
    /// `refresh_home` adds what core knows.
    invite: InviteCardModel,
    /// The person dismissed the invite card: the app's saved setting.
    invite_dismissed: bool,
    create: Option<Entity<CreateCommunityForm>>,
    desktop_sign_in: Option<DesktopSignIn>,
    subscriptions: Vec<Subscription>,
}

/// A profile page just made, for what the app adds to it (the clip library).
pub(super) struct ProfilePageOpened {
    pub(super) page: Entity<ProfilePage>,
    pub(super) user_id: String,
    pub(super) own: bool,
}

/// Another device signed in to this account, or a sign-in provider was connected to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopSignIn {
    pub ip_address: Option<String>,
    pub at_ms: i64,
    pub provider_linked: bool,
}

impl ServerAccount {
    /// The settings page's sessions tab.
    pub(super) fn sessions_tab(&self) -> Option<Entity<SessionsSettings>> {
        self.sessions.clone()
    }
}

impl AppRoot {
    /// The profile card for this user, over whatever is on screen (`ServerRoot::open_profile`).
    pub fn open_profile(
        &mut self,
        user_id: String,
        from: ProfileFrom,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.server_root.update(cx, |server, cx| {
            server.open_profile(user_id, from, window, cx)
        });
    }

    pub(super) fn open_create_community(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.server_root
            .update(cx, |server, cx| server.open_create_community(window, cx));
    }

    /// Whose profile card is open, for the rig.
    pub fn profile_open(&self, cx: &App) -> Option<String> {
        self.server_root
            .read(cx)
            .account
            .modal
            .as_ref()
            .map(|modal| modal.read(cx).user_id().to_owned())
    }

    /// The banner's notice, for the rig.
    pub fn desktop_sign_in<'a>(&self, cx: &'a App) -> Option<&'a DesktopSignIn> {
        self.server_root.read(cx).account.desktop_sign_in.as_ref()
    }

    /// The invite card was dismissed: kept on this device.
    pub(super) fn keep_invite_dismissed(&mut self, cx: &mut Context<Self>) {
        self.update_settings(cx, |settings| settings.home_invite_dismissed = true);
    }
}

impl ServerRoot {
    /// The session's Home and sessions list, with the shell. `sessions` is the settings page's
    /// tab, `invite_dismissed` what this device saved.
    pub(super) fn build_account(
        &mut self,
        sessions: Entity<SessionsSettings>,
        invite_dismissed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let home = cx.new(HomeScreen::new);
        let gate = cx.new(ZeroCommunityGate::new);
        let clock = self.time.now;
        sessions.update(cx, |sessions, cx| sessions.set_clock(clock, cx));
        let screens = self.e2ee_screens(cx);
        sessions.update(cx, |sessions, cx| sessions.set_e2ee(screens, cx));
        self.account = ServerAccount {
            subscriptions: vec![
                cx.subscribe_in(&sessions, window, Self::on_sessions),
                cx.subscribe_in(&home, window, Self::on_home),
                cx.subscribe_in(&gate, window, Self::on_home),
            ],
            sessions: Some(sessions),
            home: Some(home),
            gate: Some(gate),
            invite_dismissed,
            ..ServerAccount::default()
        };
        self.refresh_home(cx);
        // What core said before the screens were there. The app names the server.
        self.e2ee_changed(None, false, cx);
    }

    /// Signed out: nothing of this session's account stays.
    pub(super) fn drop_account(&mut self) {
        self.account = ServerAccount::default();
    }

    pub(super) fn account_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::ViewChanged {
                view: ViewKey::Profile { user_id },
            } => self.refresh_profile(user_id, cx),
            CoreEvent::ViewChanged {
                view: ViewKey::Members { community_id },
            } if self.account.modal_community.as_deref() == Some(community_id.as_str()) => {
                self.refresh_profile_member(cx)
            }
            CoreEvent::ViewChanged {
                view: ViewKey::ProfileEdit,
            } => self.refresh_profile_edit(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::Sessions,
            } => self.refresh_sessions(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::ShowCode,
            } => self.show_code_changed(cx),
            // The server was probed again: whether it offers signing in with a code.
            CoreEvent::ViewChanged {
                view: ViewKey::Session,
            } => self.refresh_sessions(cx),
            CoreEvent::ViewChanged {
                view:
                    ViewKey::Communities
                    | ViewKey::Channels { .. }
                    | ViewKey::DirectMessages
                    | ViewKey::InstancePermissions
                    | ViewKey::CommunityPermissions { .. },
            } => self.refresh_home(cx),
            CoreEvent::DesktopSignedIn {
                ip_address,
                at_ms,
                provider_linked,
                ..
            } => {
                // A later sign-in doesn't replace the warning about a connected provider.
                let was_linked = self
                    .account
                    .desktop_sign_in
                    .as_ref()
                    .is_some_and(|shown| shown.provider_linked);
                self.account.desktop_sign_in = Some(DesktopSignIn {
                    ip_address: ip_address.clone(),
                    at_ms: *at_ms,
                    provider_linked: *provider_linked || was_linked,
                });
                cx.notify();
            }
            _ => {}
        }
    }

    /// The shell went somewhere: the page there reads what it shows. A profile page made for it
    /// is handed back.
    pub(super) fn account_navigated(
        &mut self,
        route: &Route,
        max_file_bytes: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ProfilePageOpened> {
        let mut opened = None;
        // Leaving the sessions tab closes its dialog, and the code on the server with it.
        if !matches!(
            route,
            Route::Settings {
                tab: SettingsTab::Sessions
            }
        ) && self
            .core()
            .is_some_and(|core| core.show_code().step != ShowCodeStep::Closed)
        {
            self.run_show_code(
                window,
                cx,
                |core| async move { core.close_show_code().await },
            );
        }
        match route {
            Route::Settings { tab } => {
                // As the web's list refetching when it mounts: another device's sign-in comes with
                // no event to this one.
                if *tab == SettingsTab::Sessions
                    && let Some(core) = self.core()
                {
                    core.invalidate(&semaphore_core::cache::keys::op(
                        semaphore_core::cache::keys::SESSIONS,
                    ));
                    self.reread_server(window, cx);
                    if let Some(tab) = &self.account.sessions {
                        tab.update(cx, |tab, cx| tab.reopened(cx));
                    }
                }
                self.refresh_sessions(cx);
            }
            Route::Profile { user_id } => {
                if self
                    .account
                    .page
                    .as_ref()
                    .is_none_or(|page| page.read(cx).user_id() != user_id)
                {
                    let page = cx.new(|cx| ProfilePage::new(user_id.clone(), cx));
                    self.account.subscriptions.push(cx.subscribe_in(
                        &page,
                        window,
                        Self::on_profile,
                    ));
                    let own = self.my_id().as_deref() == Some(user_id.as_str());
                    opened = Some(ProfilePageOpened {
                        page: page.clone(),
                        user_id: user_id.clone(),
                        own,
                    });
                    self.account.page = Some(page);
                }
                self.refresh_profile(user_id, cx);
            }
            Route::ProfileEdit => {
                let form = cx.new(|cx| ProfileEditForm::new(window, cx));
                self.account.subscriptions.push(cx.subscribe_in(
                    &form,
                    window,
                    Self::on_profile_edit,
                ));
                if let Some(max) = max_file_bytes {
                    form.update(cx, |form, cx| form.set_max_file_bytes(Some(max), cx));
                }
                self.account.edit = Some(form);
                if let Some(me) = self.my_id() {
                    self.refresh_profile(&me, cx);
                }
                self.refresh_profile_edit(cx);
            }
            _ => {}
        }
        opened
    }

    /// The middle column for the server's account routes.
    pub(super) fn account_content(&self, route: &Route) -> Option<AnyElement> {
        match route {
            Route::Profile { .. } => self.account.page.clone().map(IntoElement::into_any_element),
            Route::ProfileEdit => self.account.edit.clone().map(IntoElement::into_any_element),
            Route::Home => {
                if ZeroCommunityGate::applies(&self.home_communities()) {
                    self.account.gate.clone().map(IntoElement::into_any_element)
                } else {
                    self.account.home.clone().map(IntoElement::into_any_element)
                }
            }
            _ => None,
        }
    }

    /// The account's dialogs and banner over the shell.
    pub(super) fn account_overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut overlays: Vec<AnyElement> = Vec::new();
        if let Some(modal) = &self.account.modal {
            overlays.push(modal.clone().into_any_element());
        }
        if let Some(form) = &self.account.create {
            overlays.push(form.clone().into_any_element());
        }
        if let Some(signed_in) = &self.account.desktop_sign_in {
            overlays.push(self.desktop_sign_in_banner(signed_in, cx));
        }
        overlays
    }

    pub(super) fn my_id(&self) -> Option<String> {
        match self.core()?.session() {
            SessionState::SignedIn { me } => Some(me.id),
            _ => None,
        }
    }

    /// The profile card for this user, over whatever is on screen. `from` says which community's
    /// roles and "Member since" it shows: the caller knows, the page under it may not (a call's
    /// participant menu over another community's channel).
    pub fn open_profile(
        &mut self,
        user_id: String,
        from: ProfileFrom,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if user_id.is_empty() {
            return;
        }
        let modal = cx.new(|cx| ProfileModal::new(user_id.clone(), cx));
        self.account
            .subscriptions
            .push(cx.subscribe_in(&modal, window, Self::on_profile));
        self.account.modal = Some(modal);
        let here = self.shell.as_ref().and_then(|shell| {
            shell
                .read(cx)
                .nav()
                .current()
                .community_id()
                .map(str::to_owned)
        });
        self.account.modal_community = from.community(here);
        self.refresh_profile(&user_id, cx);
        self.refresh_profile_member(cx);
        cx.notify();
    }

    /// The open card's roles and "Member since", from the members of the community it was opened
    /// in (`Core::members`, which loads them if they haven't been). Not there (yet): none.
    pub(super) fn refresh_profile_member(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(modal), Some(community_id)) = (
            self.core(),
            self.account.modal.clone(),
            self.account.modal_community.clone(),
        ) else {
            return;
        };
        let user_id = modal.read(cx).user_id().to_owned();
        // None while core reads the styles or online list again: the card keeps what it shows.
        let Some(list) = core.members(community_id) else {
            return;
        };
        let member = list
            .members
            .into_iter()
            .find(|member| member.user.id == user_id)
            .map(|member| ProfileMember {
                roles: member
                    .roles
                    .into_iter()
                    .map(|role| ProfileRole {
                        name: role.name,
                        colour: role.colour,
                    })
                    .collect(),
                joined_at_ms: member.joined_at_ms,
            });
        modal.update(cx, |modal, cx| modal.set_member(member, cx));
    }

    pub(super) fn profile_actions(&self, user_id: &str) -> ProfileActions {
        let Some(core) = self.core() else {
            return ProfileActions::default();
        };
        let friends = core.friends();
        let friend = if friends.friends.iter().any(|row| row.user.id == user_id) {
            FriendAction::Friends
        } else if friends
            .incoming
            .iter()
            .chain(&friends.outgoing)
            .any(|row| row.user.id == user_id)
        {
            FriendAction::Pending
        } else {
            FriendAction::Add
        };
        ProfileActions {
            can_message: true,
            friend,
        }
    }

    pub(super) fn refresh_profile(&mut self, user_id: &str, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            return;
        };
        let wanted = |id: &str| id == user_id;
        let view = || core.profile(user_id.to_owned());
        let actions = self.profile_actions(user_id);
        if let Some(modal) = self.account.modal.clone()
            && wanted(modal.read(cx).user_id())
        {
            let view = view();
            modal.update(cx, |modal, cx| {
                modal.set_view(view, cx);
                modal.set_actions(actions, cx);
            });
        }
        if let Some(page) = self.account.page.clone()
            && wanted(page.read(cx).user_id())
        {
            let view = view();
            page.update(cx, |page, cx| {
                page.set_view(view, cx);
                page.set_actions(actions, cx);
            });
        }
        if let Some(form) = self.account.edit.clone()
            && self.my_id().as_deref() == Some(user_id)
        {
            let view: ProfileView = view();
            // In a frame of its own: this may run inside the window's own update (a route change).
            let window = self.window;
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        form.update(cx, |form, cx| form.set_view(view, window, cx));
                    })
                    .ok();
            });
        }
    }

    pub(super) fn refresh_profile_edit(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(form)) = (self.core(), self.account.edit.clone()) else {
            return;
        };
        let edit = core.profile_edit();
        form.update(cx, |form, cx| form.set_edit(edit, cx));
    }

    pub(super) fn on_profile<T: 'static>(
        &mut self,
        _: &Entity<T>,
        event: &ProfileEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        match event.clone() {
            ProfileEvent::Close => {
                self.account.modal = None;
                cx.notify();
            }
            ProfileEvent::OpenPage { user_id } => {
                self.account.modal = None;
                self.navigate(Route::Profile { user_id }, cx);
            }
            ProfileEvent::Edit => {
                self.account.modal = None;
                self.navigate(Route::ProfileEdit, cx);
            }
            ProfileEvent::Message { user_id } => {
                self.account.modal = None;
                exec.run(
                    window,
                    cx,
                    async move { core.create_dm(vec![user_id], None).await },
                    |this, result, _, cx| match result {
                        Ok(dm_id) => this.navigate(Route::DirectMessage { dm_group_id: dm_id }, cx),
                        Err(error) => log::warn!("opening the DM failed: {error}"),
                    },
                );
            }
            ProfileEvent::AddFriend { user_id } => {
                let shown = user_id.clone();
                exec.run(
                    window,
                    cx,
                    async move { core.send_friend_request(user_id).await },
                    move |this, result, _, cx| {
                        if let Err(error) = result {
                            log::warn!("sending a friend request failed: {error}");
                        }
                        this.refresh_profile(&shown, cx);
                    },
                );
            }
            ProfileEvent::Back => self.go_back(cx),
            ProfileEvent::Retry => core.retry_failed(),
        }
    }

    pub(super) fn on_profile_edit(
        &mut self,
        form: &Entity<ProfileEditForm>,
        event: &ProfileEditEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        match event.clone() {
            ProfileEditEvent::PickImage { slot } => {
                let picked = crate::pick_files(
                    crate::PickRequest {
                        multiple: false,
                        prompt: "Choose",
                    },
                    cx,
                );
                let form = form.downgrade();
                cx.spawn_in(window, async move |_, cx| {
                    let Some(path) = picked.await.and_then(|paths| paths.into_iter().next()) else {
                        return;
                    };
                    let read = cx.background_spawn(async move { read_image(&path) }).await;
                    form.update(cx, |form, cx| match read {
                        Ok(file) => form.set_picked(slot, file, cx),
                        Err(message) => form.set_pick_error(slot, message, cx),
                    })
                    .ok();
                })
                .detach();
            }
            ProfileEditEvent::Save { patch } => exec.run(
                window,
                cx,
                async move { core.update_profile(*patch).await },
                |this, result, _, cx| match result {
                    // Saved: back to where the edit started (the profile page).
                    Ok(()) => this.go_back(cx),
                    Err(error) => log::warn!("saving the profile failed: {error}"),
                },
            ),
            ProfileEditEvent::Cancel => self.go_back(cx),
            ProfileEditEvent::Retry => core.retry_failed(),
        }
    }

    /// Asks the server about itself again: whether it offers signing in with a code may have
    /// changed since sign-in. A change arrives as `ViewKey::Session`.
    fn reread_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let Some(server) = core.server_info() else {
            return;
        };
        exec.run(
            window,
            cx,
            async move { core.probe_server(server.url).await },
            |_, result, _, _| {
                if let Err(error) = result {
                    log::debug!("asking the server about itself: {error}");
                }
            },
        );
    }

    /// Only while the settings page is open: the list is a request of its own.
    pub(super) fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        let on_settings = self
            .shell
            .as_ref()
            .is_some_and(|shell| matches!(shell.read(cx).nav().current(), Route::Settings { .. }));
        let (Some(core), Some(tab)) = (self.core(), self.account.sessions.clone()) else {
            return;
        };
        // Also away from settings, so a closed dialog drops what it held. Asks the server nothing.
        let offered = core
            .server_info()
            .is_some_and(|server| server.device_link_sign_in);
        let code = core.show_code();
        tab.update(cx, |tab, cx| tab.set_show_code(offered, code, cx));
        if !on_settings {
            return;
        }
        let view = core.sessions();
        let methods = core.sign_in_methods();
        tab.update(cx, |tab, cx| {
            tab.set_view(view, cx);
            tab.set_sign_in_methods(methods, cx);
        });
    }

    pub(super) fn on_sessions(
        &mut self,
        tab: &Entity<SessionsSettings>,
        event: &SessionsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let tab_entity = tab.clone();
        let tab = tab.downgrade();
        match event.clone() {
            SessionsEvent::Revoke { session_id } => exec.run(
                window,
                cx,
                async move { core.revoke_session(session_id).await },
                move |_, result, _, cx| {
                    let notice = result.err().map(|error| {
                        (
                            Severity::Danger,
                            failure("Couldn't sign that device out", &error),
                        )
                    });
                    tab.update(cx, |tab, cx| tab.set_notice(notice, cx)).ok();
                },
            ),
            SessionsEvent::RevokeOthers => {
                self.revoke_other_sessions(&tab_entity, false, window, cx)
            }
            SessionsEvent::Retry => core.retry_failed(),
            SessionsEvent::ChangeSignIn { url } => crate::open_url(&url, cx),
            SessionsEvent::Code(event) => self.on_show_code(event, window, cx),
        }
    }

    /// "Sign out all other devices". `still_listed`: one of them could not be taken off the
    /// encrypted chats' list.
    pub(super) fn revoke_other_sessions(
        &mut self,
        tab: &Entity<SessionsSettings>,
        still_listed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let tab = tab.downgrade();
        exec.run(
            window,
            cx,
            async move { core.revoke_other_sessions().await },
            move |this, result, _, cx| {
                let (notice, say) = revoked_others(result, still_listed);
                if let Some(say) = say {
                    this.say_e2ee(say, true, cx);
                }
                tab.update(cx, |tab, cx| tab.set_notice(notice, cx)).ok();
            },
        );
    }

    /// The dialog's step changed. A device that signed in, or may have, belongs in the list.
    fn show_code_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(core) = self.core()
            && matches!(
                core.show_code().step,
                ShowCodeStep::Done | ShowCodeStep::CouldNotTell
            )
        {
            core.invalidate(&semaphore_core::cache::keys::op(
                semaphore_core::cache::keys::SESSIONS,
            ));
        }
        self.refresh_sessions(cx);
    }

    fn on_show_code(&mut self, event: ShowCodeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            return;
        };
        match event {
            ShowCodeEvent::Open => {
                self.run_show_code(
                    window,
                    cx,
                    |core| async move { core.open_show_code().await },
                )
            }
            ShowCodeEvent::Prove(password) => self.run_show_code(window, cx, |core| async move {
                core.prove_with_password(password.into_text()).await
            }),
            ShowCodeEvent::Approve => self.run_show_code(window, cx, |core| async move {
                core.approve_show_code(false).await
            }),
            ShowCodeEvent::Close => {
                self.run_show_code(
                    window,
                    cx,
                    |core| async move { core.close_show_code().await },
                )
            }
            ShowCodeEvent::Copied => {
                let toast = ToastRequest::new("Copied the code").id(SHOW_CODE_TOAST);
                self.toasts().show(toast.positive(), cx);
            }
            ShowCodeEvent::SeeDevices => {
                self.run_show_code(
                    window,
                    cx,
                    |core| async move { core.close_show_code().await },
                );
                core.invalidate(&semaphore_core::cache::keys::op(
                    semaphore_core::cache::keys::SESSIONS,
                ));
                self.refresh_sessions(cx);
            }
            ShowCodeEvent::Shown(shown) => core.set_show_code_shown(shown),
        }
    }

    /// One of the dialog's commands. What it came to is in `Core::show_code`.
    fn run_show_code<F>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        command: impl FnOnce(Arc<Core>) -> F,
    ) where
        F: Future<Output = Result<(), CoreError>> + Send + 'static,
    {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        exec.run(window, cx, command(core), |_, result, _, _| {
            if let Err(error) = result {
                log::debug!("signing in with a code: {error}");
            }
        });
    }

    pub(super) fn home_communities(&self) -> Section<String> {
        let Some(core) = self.core() else {
            return Section::Loading;
        };
        match core.load_state(ViewKey::Communities) {
            LoadState::Loading => Section::Loading,
            LoadState::Failed { error } => Section::Failed(error),
            LoadState::Ready => {
                Section::Ready(core.communities().into_iter().map(|row| row.id).collect())
            }
        }
    }

    pub(super) fn refresh_home(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            return;
        };
        if !matches!(core.session(), SessionState::SignedIn { .. }) {
            return;
        }
        let communities = self.home_communities();
        let rows = core.communities();
        let mut mentions = Vec::new();
        let mut voice = Vec::new();
        for community in &rows {
            // Only communities with something to say: each one's channels are a request.
            if community.mention_count == 0 && community.unread_count == 0 {
                continue;
            }
            for channel in core.channels(community.id.clone()) {
                if channel.mention_count > 0 {
                    mentions.push(HomeMention {
                        community_id: community.id.clone(),
                        community_name: community.name.clone(),
                        channel_id: channel.id.clone(),
                        channel_name: channel.name.clone(),
                        mention_count: channel.mention_count,
                    });
                }
                if channel.kind == ChannelKind::Voice && !channel.voice_users.is_empty() {
                    voice.push(HomeVoiceChannel {
                        community_id: community.id.clone(),
                        community_name: community.name.clone(),
                        channel_id: channel.id,
                        channel_name: channel.name,
                        users: channel.voice_users,
                    });
                }
            }
        }
        let dms = core.dm_list();
        let unread_dms = match dms.state {
            LoadState::Loading => Section::Loading,
            LoadState::Failed { error } => Section::Failed(error),
            LoadState::Ready => {
                Section::Ready(dms.rows.into_iter().filter(|row| row.unread > 0).collect())
            }
        };
        fn ready<T>(communities: &Section<String>, items: Vec<T>) -> Section<T> {
            match communities {
                Section::Ready(_) => Section::Ready(items),
                Section::Failed(error) => Section::Failed(error.clone()),
                Section::Loading => Section::Loading,
            }
        }
        let invite = self.home_invite_model(&core, &communities);
        let data = HomeData {
            mentions: ready(&communities, mentions),
            voice: ready(&communities, voice),
            unread_dms,
            communities,
        };
        let can_create = core.instance_permissions().can_create_community;
        self.account.invite = invite.clone();
        if let Some(home) = self.account.home.clone() {
            home.update(cx, |home, cx| {
                home.set_data(data, cx);
                home.set_can_create_community(can_create, cx);
                home.set_invite(invite, cx);
            });
        }
        if let Some(gate) = self.account.gate.clone() {
            gate.update(cx, |gate, cx| gate.set_can_create_community(can_create, cx));
        }
    }

    pub(super) fn on_home<T: 'static>(
        &mut self,
        _: &Entity<T>,
        event: &HomeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            HomeEvent::OpenChannel {
                community_id,
                channel_id,
            } => self.navigate(
                Route::Channel {
                    community_id,
                    channel_id,
                },
                cx,
            ),
            HomeEvent::OpenDm { group_id } => self.navigate(
                Route::DirectMessage {
                    dm_group_id: group_id,
                },
                cx,
            ),
            HomeEvent::OpenNotifications => self.toggle_centre(cx),
            HomeEvent::OpenDms => self.navigate(Route::DirectMessages, cx),
            HomeEvent::Retry(_) => {
                if let Some(core) = self.core() {
                    core.retry_failed();
                }
            }
            HomeEvent::CreateCommunity => self.open_create_community(window, cx),
            HomeEvent::Invite(event) => self.on_invite_card(event, window, cx),
        }
    }

    /// What Home's invite card shows: `useHomeInviteCard` and `useInvitableCommunities` - who may
    /// create instance invites, which communities this user may invite to, and the app's own part
    /// (a request in flight, the last code, the notice).
    pub(super) fn home_invite_model(
        &self,
        core: &semaphore_core::Core,
        communities: &Section<String>,
    ) -> InviteCardModel {
        let instance = core.instance_permissions();
        let previous = &self.account.invite;
        let mut model = InviteCardModel {
            visible: instance.can_create_invite && !self.account.invite_dismissed,
            can_manage: instance.admin.invites_read,
            loading: false,
            communities: Vec::new(),
            creating: previous.creating,
            code: previous.code.clone(),
        };
        // The instance owner skips RBAC, so their capabilities need no roles read and the button
        // is ready at once, as the web's `isOwner` does.
        let owner = instance.admin.is_owner;
        if model.visible && (matches!(communities, Section::Loading) && !owner) {
            model.loading = true;
        } else if model.visible {
            for community in core.communities() {
                let permissions = core.community_permissions(community.id.clone());
                if permissions.state == LoadState::Loading && !owner {
                    model.loading = true;
                }
                if permissions.caps.create_invite {
                    model.communities.push(InviteCommunity {
                        id: community.id,
                        name: community.name,
                    });
                }
            }
        }
        model
    }

    /// The invite card's notice, as a toast (the web's snackbar): a failure is danger.
    pub(super) fn show_invite_notice(&mut self, notice: InviteNotice, cx: &mut Context<Self>) {
        let request = ToastRequest::new(notice.text).id(INVITE_NOTICE);
        let request = if notice.failed {
            request.danger()
        } else {
            request.positive()
        };
        self.toasts().show(request, cx);
    }

    pub(super) fn on_invite_card(
        &mut self,
        event: InviteEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InviteEvent::QuickInvite => {
                let (Some(core), Some(exec)) = (
                    self.core(),
                    self.services.as_ref().map(|services| services.exec.clone()),
                ) else {
                    return;
                };
                let targets = quick_invite_targets(&self.account.invite.communities);
                if self.account.invite.creating || self.account.invite.loading {
                    return;
                }
                self.account.invite.creating = true;
                self.toasts().dismiss(INVITE_NOTICE, cx);
                self.refresh_home(cx);
                let now = i64::try_from(self.clock.now_ms()).unwrap_or(i64::MAX);
                let draft = InstanceInviteDraft {
                    community_ids: targets,
                    max_uses: Some(INVITE_USES),
                    valid_until_ms: Some(now + INVITE_DAYS * 24 * 60 * 60 * 1000),
                };
                // This session's Home: a sign-out (and maybe someone else's sign-in) before the
                // answer makes a new one, and the answer belongs to neither.
                let session_home = self.account.home.as_ref().map(Entity::entity_id);
                exec.run(
                    window,
                    cx,
                    async move { core.create_instance_invite(draft).await },
                    move |this, result, _, cx| {
                        if this.account.home.as_ref().map(Entity::entity_id) != session_home {
                            return;
                        }
                        this.account.invite.creating = false;
                        match result {
                            Ok(code) => {
                                let copied = this.copy_home_invite(&code, cx);
                                this.account.invite.code = Some(code);
                                this.show_invite_notice(
                                    if copied {
                                        InviteNotice::copied()
                                    } else {
                                        InviteNotice::failed(NOTICE_COPY_FAILED_AFTER_CREATE)
                                    },
                                    cx,
                                );
                            }
                            Err(error) => {
                                log::warn!("creating an invite from Home: {error}");
                                this.show_invite_notice(
                                    InviteNotice::failed(NOTICE_CREATE_FAILED),
                                    cx,
                                );
                            }
                        }
                        this.refresh_home(cx);
                    },
                );
            }
            InviteEvent::Copy => {
                let Some(code) = self.account.invite.code.clone() else {
                    return;
                };
                let copied = self.copy_home_invite(&code, cx);
                self.show_invite_notice(
                    if copied {
                        InviteNotice::copied()
                    } else {
                        InviteNotice::failed(NOTICE_COPY_FAILED)
                    },
                    cx,
                );
                self.refresh_home(cx);
            }
            InviteEvent::Manage => {
                self.navigate(
                    Route::Admin {
                        page: AdminPage::Invites,
                    },
                    cx,
                );
            }
            InviteEvent::Dismiss => {
                self.account.invite_dismissed = true;
                cx.emit(ServerEvent::InviteCardDismissed);
                self.refresh_home(cx);
            }
        }
    }

    /// The card's link on the clipboard, as the web's `copyToClipboard` does. False when this
    /// session has no server to build the link from.
    pub(super) fn copy_home_invite(&self, code: &str, cx: &mut Context<Self>) -> bool {
        let Some(base) = self
            .services
            .as_ref()
            .and_then(|services| services.backend.server_url())
        else {
            return false;
        };
        let url = semaphore_ui::community_settings::rules::invite_url(&base, code);
        cx.write_to_clipboard(ClipboardItem::new_string(url));
        true
    }

    pub(super) fn open_create_community(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| CreateCommunityForm::new(window, cx));
        self.account
            .subscriptions
            .push(cx.subscribe_in(&form, window, Self::on_create_community));
        self.account.create = Some(form);
        cx.notify();
    }

    pub(super) fn on_create_community(
        &mut self,
        form: &Entity<CreateCommunityForm>,
        event: &CreateCommunityEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            CreateCommunityEvent::Submit(community) => {
                let (Some(core), Some(exec)) = (
                    self.core(),
                    self.services.as_ref().map(|services| services.exec.clone()),
                ) else {
                    return;
                };
                form.update(cx, |form, cx| {
                    form.set_error(None, cx);
                    form.set_busy(true, cx);
                });
                let form = form.downgrade();
                exec.run(
                    window,
                    cx,
                    async move { core.create_community(community).await },
                    move |this, result, _, cx| match result {
                        Ok(created) => {
                            this.account.create = None;
                            this.navigate(
                                Route::Community {
                                    community_id: created.id,
                                },
                                cx,
                            );
                        }
                        Err(error) => {
                            form.update(cx, |form, cx| {
                                form.set_busy(false, cx);
                                form.set_error(Some(failure("Couldn't create it", &error)), cx);
                            })
                            .ok();
                        }
                    },
                );
            }
            CreateCommunityEvent::Cancel => {
                self.account.create = None;
                cx.notify();
            }
        }
    }

    pub(super) fn desktop_sign_in_banner(
        &self,
        signed_in: &DesktopSignIn,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let message = semaphore_core::wording::new_sign_in(
            signed_in.ip_address.as_deref(),
            signed_in.provider_linked,
        );
        let review = cx.entity().downgrade();
        let dismiss = review.clone();
        div()
            .absolute()
            .top(px(12.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .px(px(16.))
            .child(
                div()
                    .id("desktop-sign-in-banner")
                    .test_support()
                    .occlude()
                    .w_full()
                    .max_w(px(640.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(8.))
                    .rounded(px(8.))
                    .bg(cx.sem().role.surface)
                    .shadow_lg()
                    .child(Alert::new("root-account-alert", Severity::Warning, message))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new("desktop-sign-in-dismiss", "Dismiss")
                                    .text()
                                    .on_click(move |_, _, cx| {
                                        dismiss
                                            .update(cx, |this, cx| {
                                                this.account.desktop_sign_in = None;
                                                cx.notify();
                                            })
                                            .ok();
                                    }),
                            )
                            .child(
                                Button::new("desktop-sign-in-review", "Review sessions")
                                    .primary()
                                    .on_click(move |_, _, cx| {
                                        review
                                            .update(cx, |this, cx| {
                                                this.account.desktop_sign_in = None;
                                                this.navigate(
                                                    Route::Settings {
                                                        tab: SettingsTab::Sessions,
                                                    },
                                                    cx,
                                                );
                                            })
                                            .ok();
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn failure(what: &str, error: &CoreError) -> String {
    match error {
        CoreError::Failed { message } => format!("{what}: {message}"),
        CoreError::Unavailable { what: why } => format!("{what}: {why}"),
        cancelled @ CoreError::Cancelled { .. } => format!("{what}: {cancelled}"),
        CoreError::Refused { message, .. } | CoreError::RoleChanged { message, .. } => {
            message.clone()
        }
        server @ CoreError::Server { .. } => match server.shown() {
            Some(line) => format!("{what}: {line}"),
            None => what.to_owned(),
        },
    }
}

/// A picked image's bytes, for `ProfileEditForm::set_picked` and the community settings' pictures
/// (which check type and size).
pub(super) fn read_image(path: &std::path::Path) -> Result<DraftFile, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("Couldn't read that file: {error}"))?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".to_owned());
    Ok(DraftFile {
        mime_type: crate::conversation::mime_for(&name),
        name,
        bytes,
    })
}

/// The line over the list once the other sessions are ended or not, and the toast in its place:
/// that they are signed out is said only when they are.
fn revoked_others(
    result: Result<u32, CoreError>,
    still_listed: bool,
) -> (Option<(Severity, String)>, Option<&'static str>) {
    match result {
        Ok(_) if still_listed => (
            None,
            Some(semaphore_core::e2ee::words::SIGNED_OUT_SOME_LISTED),
        ),
        Ok(count) => {
            let line = match count {
                1 => "Signed out 1 other device".to_owned(),
                count => format!("Signed out {count} other devices"),
            };
            (Some((Severity::Success, line)), None)
        }
        Err(error) => {
            let line = failure("Couldn't sign the other devices out", &error);
            (Some((Severity::Danger, line)), None)
        }
    }
}

#[cfg(test)]
mod revoke_tests {
    use super::*;
    use core::prelude::v1::test;
    use semaphore_core::e2ee::words;

    #[test]
    fn the_others_are_said_to_be_signed_out_only_once_they_are() {
        let (notice, say) = revoked_others(Ok(2), true);
        assert_eq!((notice, say), (None, Some(words::SIGNED_OUT_SOME_LISTED)));
        let (notice, say) = revoked_others(Ok(2), false);
        assert_eq!(
            notice.map(|n| n.1),
            Some("Signed out 2 other devices".into())
        );
        assert_eq!(say, None);
        for still_listed in [false, true] {
            let error = CoreError::Failed {
                message: "offline".into(),
            };
            let (notice, say) = revoked_others(Err(error), still_listed);
            assert_eq!(notice.map(|n| n.0), Some(Severity::Danger));
            assert_eq!(say, None);
        }
    }
}
