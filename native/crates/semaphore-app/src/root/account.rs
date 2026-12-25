//! W3's signed-in wiring: profiles, the settings page, Home and creating a community.
//!
//! - **Profiles.** A click on a user (a message's author or avatar, a mention, a member, a friend's
//!   "View Profile", a one-to-one DM's name) opens `ProfileModal` over the shell; "View Profile"
//!   goes to `Route::Profile`, and on this user's own page "Edit Profile" to `Route::ProfileEdit`,
//!   whose pictures come from the file picker (`crate::pick_files`). Driven by `Core::profile`,
//!   `Core::profile_edit` and `Core::update_profile`.
//! - **Settings** (`Route::Settings { tab }`), one `SettingsScreen` per session: notifications
//!   (W2's section, unchanged), voice and video (the local settings, applied to the engine at once),
//!   appearance (`Core::appearance`, drawn by the whole app as soon as it's read), sessions, and the
//!   desktop app (close to tray, `semaphore://` links, link preview images).
//! - **Home** (`Route::Home`): `HomeScreen`, or `ZeroCommunityGate` for someone in no community.
//!   "Create a community" there and the rail's "+" open `CreateCommunityForm`; a created community
//!   opens.
//! - **`CoreEvent::DesktopSignedIn`**: a banner until dismissed, with a way to the sessions.

use super::AppRoot;
use crate::settings::{InputMode, MicQuality, ShareSize};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::CoreEvent;
use semaphore_core::model::{
    AdminPage, ChannelKind, DraftFile, InstanceInviteDraft, LoadState, ProfileView, SessionState,
    ShareResolution, ViewKey,
};
use semaphore_core::platform::CoreError;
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
use semaphore_ui::settings::{
    AppearanceEvent, AppearanceSettings, CameraTestEvent, DesktopAppEvent, DesktopAppSettings,
    DesktopAppState, DeviceLists, DeviceOption, EncoderOption, LinkHandler, PrivacyEvent,
    PrivacySettings, Processing, SessionsEvent, SessionsSettings, SettingsScreen,
    SettingsShellEvent, SettingsTab, ShareQuality, VoiceLimits, VoiceSettingsEvent,
    VoiceVideoSettings, VoiceVideoState,
};

/// How often the mic test's meter is fed while a test runs.
const MIC_TEST_POLL: std::time::Duration = std::time::Duration::from_millis(50);
/// How often the camera test looks for preview frames while a test runs.
const CAMERA_TEST_POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// A desktop app signed in to this account: where from, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopSignIn {
    pub ip_address: Option<String>,
    pub at_ms: i64,
}

/// How long the invite card's notice stays, as the web's snackbar.
/// The invite card's notices' subject: one at a time, a newer one replaces the last.
pub(super) const INVITE_NOTICE: &str = "home-invite-notice";

/// Which community a profile card is opened from, for its roles and "Member since".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileFrom {
    /// The page it was opened on: a channel's members, its messages, a voice room's pre-join.
    Here,
    /// This community: a moderation menu's, or the call's.
    Community(String),
    /// None: a DM, the friends list, the inbox.
    Nowhere,
}

impl ProfileFrom {
    /// A call's participant: the call's community, or none for a DM call.
    pub fn call(community_id: Option<String>) -> Self {
        community_id.map_or(Self::Nowhere, Self::Community)
    }

    /// The community, given the one the current page is inside (`here`).
    pub fn community(self, here: Option<String>) -> Option<String> {
        match self {
            Self::Here => here,
            Self::Community(id) => Some(id),
            Self::Nowhere => None,
        }
    }
}

#[cfg(test)]
mod profile_from_tests {
    use super::ProfileFrom;

    #[test]
    fn the_caller_decides_the_profiles_community_not_the_page() {
        let here = || Some("page-community".to_owned());
        assert_eq!(ProfileFrom::Here.community(here()), here());
        assert_eq!(ProfileFrom::Here.community(None), None);
        // A call's participant menu over another community's page: the call's community.
        assert_eq!(
            ProfileFrom::call(Some("call-community".into())).community(here()),
            Some("call-community".to_owned())
        );
        // A DM call, a DM, the friends list or the inbox: none, whatever page is under it.
        assert_eq!(ProfileFrom::call(None).community(here()), None);
        assert_eq!(ProfileFrom::Nowhere.community(here()), None);
        assert_eq!(
            ProfileFrom::Community("menu-community".into()).community(None),
            Some("menu-community".to_owned())
        );
    }
}

#[derive(Default)]
pub(super) struct Account {
    pub(super) settings: Option<Entity<SettingsScreen>>,
    modal: Option<Entity<ProfileModal>>,
    /// The community the profile card was opened in, for its roles and "Member since".
    modal_community: Option<String>,
    page: Option<Entity<ProfilePage>>,
    edit: Option<Entity<ProfileEditForm>>,
    home: Option<Entity<HomeScreen>>,
    gate: Option<Entity<ZeroCommunityGate>>,
    /// Home's invite card: the app's part (in flight, the last code, the notice), while
    /// `refresh_home` adds what core knows.
    invite: InviteCardModel,
    /// Takes the invite card's notice away after a while, as the web's snackbar hides.
    create: Option<Entity<CreateCommunityForm>>,
    desktop_sign_in: Option<DesktopSignIn>,
    links: LinkHandler,
    /// W4: the settings page's mic test while it runs, and the task feeding its meter. Dropping it
    /// closes the mic.
    mic_test: Option<(semaphore_media_livekit::InputTest, Task<()>)>,
    /// W15: the settings page's camera test while it runs, and the task feeding its preview.
    /// Dropping it closes the camera.
    camera_test: Option<(semaphore_media_livekit::CameraTest, Task<()>)>,
    /// The appearance settings couldn't be read this session, and that was logged.
    appearance_read_failed: bool,
    /// The outcome of the last "Export logs", shown under the button.
    logs_note: Option<(Severity, String)>,
    subscriptions: Vec<Subscription>,
}

impl AppRoot {
    /// The session's account screens, with the shell.
    pub(super) fn build_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let screen = cx.new(|cx| SettingsScreen::new(window, cx));
        let home = cx.new(HomeScreen::new);
        let gate = cx.new(ZeroCommunityGate::new);
        let (notifications, voice, appearance, privacy, sessions, desktop) = {
            let screen = screen.read(cx);
            (
                screen.notifications(),
                screen.voice(),
                screen.appearance(),
                screen.privacy(),
                screen.sessions(),
                screen.desktop(),
            )
        };
        notifications.update(cx, |section, cx| {
            section.set_local_timezone(semaphore_core::notify::system_timezone(), cx)
        });
        voice.update(cx, |voice, cx| voice.set_limits(VoiceLimits::default(), cx));
        let zoom_percent = self.settings.get().zoom_percent;
        appearance.update(cx, |tab, cx| tab.set_zoom(zoom_percent, window, cx));
        let clock = self.config.time.now;
        sessions.update(cx, |sessions, cx| sessions.set_clock(clock, cx));
        self.account = Account {
            subscriptions: vec![
                cx.subscribe_in(&screen, window, Self::on_settings_shell),
                cx.subscribe_in(&voice, window, Self::on_voice_settings),
                cx.subscribe_in(&appearance, window, Self::on_appearance),
                cx.subscribe_in(&privacy, window, Self::on_privacy),
                cx.subscribe_in(&screen.read(cx).language(), window, Self::on_language),
                cx.subscribe_in(&sessions, window, Self::on_sessions),
                cx.subscribe_in(&desktop, window, Self::on_desktop_settings),
                cx.subscribe_in(&home, window, Self::on_home),
                cx.subscribe_in(&gate, window, Self::on_home),
            ],
            settings: Some(screen),
            home: Some(home),
            gate: Some(gate),
            ..Account::default()
        };
        // W2's notification settings section, now the settings page's first tab.
        self.adopt_notification_settings(notifications, window, cx);
        // The voice tab's camera test draws on this window's frames, made before sign-in.
        if let Some(frames) = self.frames.clone() {
            self.attach_voice_frames(frames, cx);
        }
        self.refresh_voice_tab(window, cx);
        self.refresh_appearance(cx);
        self.refresh_privacy(cx);
        self.start_dictionary(cx);
        self.refresh_desktop_tab(cx);
        self.refresh_links(cx);
        self.refresh_home(cx);
    }

    /// Signed out: nothing of this session's account stays.
    pub(super) fn drop_account(&mut self) {
        self.account = Account::default();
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
                view: ViewKey::Appearance,
            } => self.refresh_appearance(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::Dictionary,
            } => self.refresh_dictionary(cx),
            CoreEvent::ViewChanged {
                view:
                    ViewKey::Communities
                    | ViewKey::Channels { .. }
                    | ViewKey::DirectMessages
                    | ViewKey::InstancePermissions
                    | ViewKey::CommunityPermissions { .. },
            } => self.refresh_home(cx),
            CoreEvent::DesktopSignedIn {
                ip_address, at_ms, ..
            } => {
                self.account.desktop_sign_in = Some(DesktopSignIn {
                    ip_address: ip_address.clone(),
                    at_ms: *at_ms,
                });
                cx.notify();
            }
            _ => {}
        }
    }

    /// The shell went somewhere: the page there reads what it shows.
    pub(super) fn account_navigated(
        &mut self,
        route: &Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The mic test is the voice tab's: leaving it closes the mic. So is the camera test.
        if !matches!(
            route,
            Route::Settings {
                tab: SettingsTab::VoiceVideo
            }
        ) {
            self.stop_mic_test(cx);
            self.stop_camera_test(cx);
        }
        match route {
            Route::Settings { tab } => {
                if let Some(screen) = self.account.settings.clone()
                    && screen.read(cx).tab() != *tab
                {
                    screen.update(cx, |screen, cx| screen.set_tab(*tab, cx));
                }
                // As the web's list refetching when it mounts: another device's sign-in comes with
                // no event to this one.
                if *tab == SettingsTab::Sessions
                    && let Some(core) = self.core()
                {
                    core.invalidate(&semaphore_core::cache::keys::op(
                        semaphore_core::cache::keys::SESSIONS,
                    ));
                }
                self.refresh_sessions(cx);
                self.refresh_voice_tab(window, cx);
                self.refresh_desktop_tab(cx);
                self.refresh_links(cx);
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
                    self.replay_profile_opened(&page, user_id, own, window, cx);
                    self.account.page = Some(page);
                }
                self.refresh_profile(user_id, cx);
            }
            Route::Invite { invite_code } => self.signed_in_invite(invite_code, window, cx),
            Route::ProfileEdit => {
                let form = cx.new(|cx| ProfileEditForm::new(window, cx));
                self.account.subscriptions.push(cx.subscribe_in(
                    &form,
                    window,
                    Self::on_profile_edit,
                ));
                if let Some(max) = self
                    .server_info
                    .as_ref()
                    .and_then(|info| info.max_file_bytes)
                {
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
    }

    /// The session's settings screen, once built.
    pub(super) fn account_settings(&self) -> Option<Entity<SettingsScreen>> {
        self.account.settings.clone()
    }

    /// The middle column for the routes this module owns.
    pub(super) fn account_content(&self, route: &Route, cx: &App) -> Option<AnyElement> {
        match route {
            Route::Settings { .. } => self
                .account
                .settings
                .clone()
                .map(IntoElement::into_any_element),
            Route::Profile { .. } => self.account.page.clone().map(IntoElement::into_any_element),
            Route::ProfileEdit => self.account.edit.clone().map(IntoElement::into_any_element),
            Route::Invite { invite_code } => self.signed_in_invite_element(invite_code),
            Route::Home => {
                let communities = self.home_communities();
                if ZeroCommunityGate::applies(&communities) {
                    self.account.gate.clone().map(IntoElement::into_any_element)
                } else {
                    let _ = cx;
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

    fn my_id(&self) -> Option<String> {
        match self.core()?.session() {
            SessionState::SignedIn { me } => Some(me.id),
            _ => None,
        }
    }

    pub(super) fn shell_navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| shell.navigate(route, cx));
        }
    }

    fn shell_back(&mut self, cx: &mut Context<Self>) {
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| shell.go_back(cx));
        }
    }

    /// Opens the settings page on `tab`.
    pub fn open_settings(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.shell_navigate(Route::Settings { tab }, cx);
    }

    // ---- Profiles. ----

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
    fn refresh_profile_member(&mut self, cx: &mut Context<Self>) {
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

    /// Whose profile card is open, for the rig.
    pub fn profile_open(&self, cx: &App) -> Option<String> {
        self.account
            .modal
            .as_ref()
            .map(|modal| modal.read(cx).user_id().to_owned())
    }

    fn profile_actions(&self, user_id: &str) -> ProfileActions {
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

    fn refresh_profile(&mut self, user_id: &str, cx: &mut Context<Self>) {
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

    fn refresh_profile_edit(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(form)) = (self.core(), self.account.edit.clone()) else {
            return;
        };
        let edit = core.profile_edit();
        form.update(cx, |form, cx| form.set_edit(edit, cx));
    }

    fn on_profile<T: 'static>(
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
                self.shell_navigate(Route::Profile { user_id }, cx);
            }
            ProfileEvent::Edit => {
                self.account.modal = None;
                self.shell_navigate(Route::ProfileEdit, cx);
            }
            ProfileEvent::Message { user_id } => {
                self.account.modal = None;
                exec.run(
                    window,
                    cx,
                    async move { core.create_dm(vec![user_id], None).await },
                    |this, result, _, cx| match result {
                        Ok(dm_id) => {
                            this.shell_navigate(Route::DirectMessage { dm_group_id: dm_id }, cx)
                        }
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
            ProfileEvent::Back => self.shell_back(cx),
            ProfileEvent::Retry => core.retry_failed(),
        }
    }

    fn on_profile_edit(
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
                    Ok(()) => this.shell_back(cx),
                    Err(error) => log::warn!("saving the profile failed: {error}"),
                },
            ),
            ProfileEditEvent::Cancel => self.shell_back(cx),
            ProfileEditEvent::Retry => core.retry_failed(),
        }
    }

    // ---- Settings. ----

    fn on_settings_shell(
        &mut self,
        _: &Entity<SettingsScreen>,
        event: &SettingsShellEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SettingsShellEvent::TabChanged(tab) => {
                if let Some(shell) = self.shell.clone() {
                    let tab = *tab;
                    shell.update(cx, |shell, cx| {
                        shell.replace_route(Route::Settings { tab }, cx)
                    });
                }
            }
            SettingsShellEvent::Close => self.shell_back(cx),
        }
    }

    pub(super) fn voice_tab(&self, cx: &App) -> Option<Entity<VoiceVideoSettings>> {
        self.account
            .settings
            .as_ref()
            .map(|screen| screen.read(cx).voice())
    }

    /// The voice tab from the settings, and the engine's devices.
    fn refresh_voice_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.voice_tab(cx) else {
            return;
        };
        let state = voice_state(&self.settings.get().voice);
        let devices = self.device_lists();
        let openh264 = self.openh264.status.clone();
        tab.update(cx, |tab, cx| {
            tab.set_devices(devices, window, cx);
            tab.set_state(state, window, cx);
            tab.set_openh264_status(openh264, cx);
        });
        // The encoders this machine has, listed off the UI thread when the page opens. The
        // registry and file checks activate nothing.
        let encoder_tab = tab.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let options = cx
                .background_spawn(async move { semaphore_media_livekit::video_encoder_options() })
                .await;
            let options = options
                .into_iter()
                .map(|option| EncoderOption {
                    id: option.id,
                    label: option.label,
                })
                .collect();
            encoder_tab
                .update_in(cx, |tab, window, cx| {
                    tab.set_encoder_options(options, window, cx)
                })
                .ok();
        })
        .detach();
    }

    fn device_lists(&self) -> DeviceLists {
        let Some(voice) = &self.voice else {
            return DeviceLists::default();
        };
        let audio = voice.devices();
        let option = |device: semaphore_media_livekit::audio::AudioDevice| DeviceOption {
            id: device.id,
            name: device.name,
            is_default: device.is_default,
        };
        DeviceLists {
            state: LoadState::Ready,
            inputs: audio.inputs.into_iter().map(option).collect(),
            outputs: audio.outputs.into_iter().map(option).collect(),
            cameras: voice
                .engine
                .cameras()
                .into_iter()
                .map(|(id, name)| DeviceOption {
                    id,
                    name,
                    is_default: false,
                })
                .collect(),
        }
    }

    fn on_voice_settings(
        &mut self,
        _: &Entity<VoiceVideoSettings>,
        event: &VoiceSettingsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            VoiceSettingsEvent::Changed(state) => {
                let state = state.clone();
                let camera_before = self.settings.get().voice.camera_device.clone();
                self.update_settings(cx, |settings| {
                    apply_voice_state(&mut settings.voice, &state)
                });
                if let Some(core) = self.core() {
                    core.set_soundboard_volume(u32::from(
                        self.settings.get().voice.soundboard_volume,
                    ));
                }
                self.sync_openh264(cx);
                if let Some(voice) = &self.voice {
                    voice.apply_settings(&self.settings.get().voice);
                }
                // The in-app players play on the same output as calls.
                if let Some(players) = &self.players {
                    players.set_output_device(self.settings.get().voice.output_device.clone());
                }
                // Push to talk's key and mode changed: the bar follows now, and a key held under
                // the old setting is released (`refresh_stage`).
                self.refresh_stage(cx);
                // A camera test follows the selection: the new camera opens without a press.
                if self.settings.get().voice.camera_device != camera_before
                    && self.account.camera_test.is_some()
                {
                    self.start_camera_test(cx);
                }
            }
            VoiceSettingsEvent::PlayTestSound => {
                self.play_test_sound();
            }
            VoiceSettingsEvent::RefreshDevices => self.refresh_voice_tab(window, cx),
            VoiceSettingsEvent::StartMicTest => self.start_mic_test(cx),
            VoiceSettingsEvent::StopMicTest => self.stop_mic_test(cx),
            VoiceSettingsEvent::StartCameraTest => self.start_camera_test(cx),
            VoiceSettingsEvent::StopCameraTest => self.stop_camera_test(cx),
        }
    }

    /// W4: the mic test: the selected input's level into the tab's meter, no playback.
    fn start_mic_test(&mut self, cx: &mut Context<Self>) {
        let Some(voice) = self.voice.clone() else {
            return;
        };
        let test = match voice.engine.start_input_test(false) {
            Ok(test) => test,
            Err(error) => {
                log::warn!("mic test: {error}");
                if let Some(tab) = self.voice_tab(cx) {
                    tab.update(cx, |tab, cx| tab.set_mic_level(None, cx));
                }
                return;
            }
        };
        let feed = cx.spawn(async move |this, cx| {
            loop {
                let fed = this.update(cx, |this, cx| {
                    // A call that started took the mic and stopped the test: the button and the
                    // meter say so.
                    if this
                        .account
                        .mic_test
                        .as_ref()
                        .is_some_and(|(test, _)| !test.is_running())
                    {
                        this.stop_mic_test(cx);
                        return false;
                    }
                    let level = this.account.mic_test.as_ref().map(|(test, _)| test.level());
                    if let (Some(level), Some(tab)) = (level, this.voice_tab(cx)) {
                        tab.update(cx, |tab, cx| tab.set_mic_level(Some(level), cx));
                    }
                    level.is_some()
                });
                if !matches!(fed, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(MIC_TEST_POLL).await;
            }
        });
        self.account.mic_test = Some((test, feed));
        if let Some(tab) = self.voice_tab(cx) {
            tab.update(cx, |tab, cx| tab.set_mic_level(Some(0.), cx));
        }
    }

    /// The window went to the tray, or is closing: a settings-page test left running would keep the
    /// mic or the camera open with nothing on screen to show it or stop it.
    pub fn window_hidden(&mut self, cx: &mut Context<Self>) {
        self.stop_mic_test(cx);
        self.stop_camera_test(cx);
        // Nothing draws while it's hidden: a good moment to give freed memory back.
        crate::memory::trim_soon(cx);
    }

    /// Stops the mic test, if one runs: its mic closes, its meter goes.
    pub(super) fn stop_mic_test(&mut self, cx: &mut Context<Self>) {
        if self.account.mic_test.take().is_some()
            && let Some(tab) = self.voice_tab(cx)
        {
            tab.update(cx, |tab, cx| tab.set_mic_level(None, cx));
        }
    }

    /// The mic test's level now, for the rig: `None` while none runs.
    pub fn mic_test_level(&self) -> Option<f32> {
        self.account
            .mic_test
            .as_ref()
            .filter(|(test, _)| test.is_running())
            .map(|(test, _)| test.level())
    }

    // ---- The camera test. ----

    /// W15: the camera test: the selected camera's picture in the tab's preview, nothing sent.
    /// The engine opens it and hands frames to this window's `VideoFrames`; the loop here tells the
    /// tab when the first one arrives and why a capture ends.
    fn start_camera_test(&mut self, cx: &mut Context<Self>) {
        let Some(voice) = self.voice.clone() else {
            return;
        };
        // "Try again", or a changed camera while one runs: the old capture lets the camera go first.
        self.stop_camera_test(cx);
        let test = match voice.engine.start_camera_test() {
            Ok(test) => test,
            Err(reason) => {
                log::warn!("camera test: {reason}");
                if let Some(tab) = self.voice_tab(cx) {
                    tab.update(cx, |tab, cx| {
                        tab.camera_test_event(
                            CameraTestEvent::Failed {
                                reason: reason.into(),
                            },
                            cx,
                        )
                    });
                }
                return;
            }
        };
        let feed = cx.spawn(async move |this, cx| {
            loop {
                let fed = this.update(cx, |this, cx| {
                    let Some((test, _)) = this.account.camera_test.as_ref() else {
                        return false;
                    };
                    let (running, failed, frames) =
                        (test.is_running(), test.failed(), test.frames());
                    if !running {
                        // A call took the camera, or it ended on its own.
                        this.stop_camera_test(cx);
                        if let Some(reason) = failed
                            && let Some(tab) = this.voice_tab(cx)
                        {
                            tab.update(cx, |tab, cx| {
                                tab.camera_test_event(
                                    CameraTestEvent::Failed {
                                        reason: reason.into(),
                                    },
                                    cx,
                                )
                            });
                        }
                        return false;
                    }
                    let Some(tab) = this.voice_tab(cx) else {
                        return false;
                    };
                    if frames > 0 {
                        tab.update(cx, |tab, cx| {
                            tab.camera_test_event(CameraTestEvent::Frame, cx)
                        });
                    } else {
                        // Nothing yet: the spinner still has to be drawn again.
                        tab.update(cx, |_, cx| cx.notify());
                    }
                    true
                });
                if !matches!(fed, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(CAMERA_TEST_POLL).await;
            }
        });
        self.account.camera_test = Some((test, feed));
        if let Some(tab) = self.voice_tab(cx) {
            tab.update(cx, |tab, cx| {
                tab.camera_test_event(CameraTestEvent::Start, cx)
            });
        }
    }

    /// Stops the camera test, if one runs: the camera closes, and the tab's preview empties.
    pub(super) fn stop_camera_test(&mut self, cx: &mut Context<Self>) {
        if self.account.camera_test.take().is_some()
            && let Some(tab) = self.voice_tab(cx)
        {
            tab.update(cx, |tab, cx| {
                tab.camera_test_event(CameraTestEvent::Stop, cx)
            });
        }
    }

    /// The camera test's frame count now, for the rig: `None` while none runs.
    pub fn camera_test_frames(&self) -> Option<u64> {
        self.account
            .camera_test
            .as_ref()
            .filter(|(test, _)| test.is_running())
            .map(|(test, _)| test.frames())
    }

    /// The camera the test opened, for the rig: the id the engine's sources were asked for.
    pub fn camera_test_device(&self) -> Option<String> {
        self.account
            .camera_test
            .as_ref()
            .and_then(|(test, _)| test.device())
    }

    /// The window's video frames for the camera test's preview, once the window has them.
    pub(super) fn attach_voice_frames(
        &mut self,
        frames: std::sync::Arc<semaphore_ui::voice::VideoFrames>,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.voice_tab(cx) {
            tab.update(cx, |tab, cx| tab.set_frames(frames, cx));
        }
    }

    // ---- Appearance. ----

    /// The appearance tab, and the whole app drawn in it: as soon as core has it, and on every
    /// change (core shows a change at once).
    pub(super) fn refresh_appearance(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            return;
        };
        if !matches!(core.session(), SessionState::SignedIn { .. }) {
            return;
        }
        let view = core.appearance();
        if let Some(tab) = self.appearance_tab(cx) {
            let view = view.clone();
            tab.update(cx, |tab, cx| tab.set_view(view, cx));
        }
        self.refresh_privacy(cx);
        // The one switch for pictures from other sites: the server's, so every client gates the
        // same content; off until it has answered for this account, and off if it can't be read.
        // Off drops what was kept and stops every fetch (`media_apply_third_party`).
        let remote = super::media::remote_content_allowed(
            &view,
            self.settings.get().third_party_media,
            self.media_pending_off(),
        );
        if let LoadState::Failed { error } = &view.state
            && !self.account.appearance_read_failed
        {
            self.account.appearance_read_failed = true;
            log::warn!(
                "reading the appearance settings failed; pictures from other sites stay off: {}",
                error.message
            );
        }
        if self
            .media
            .as_ref()
            .is_some_and(|media| media.previews.allowed() != remote)
        {
            self.media_apply_third_party(remote, cx);
        }
        if view.state != LoadState::Ready {
            return;
        }
        self.media_settle_pending_off(cx);
        let system = semaphore_ui::theme::system_mode(cx);
        let choice = semaphore_ui::settings::theme_input(view.appearance, system);
        let current = cx
            .try_global::<semaphore_ui::theme::Sem>()
            .map(|sem| sem.input);
        if current != Some(choice) {
            semaphore_ui::theme::apply(choice, cx);
        }
        let name = choice.name();
        if self.settings.get().theme.as_deref() != Some(name.as_str()) {
            self.update_settings(cx, |settings| settings.theme = Some(name));
        }
    }

    pub(super) fn appearance_tab(&self, cx: &App) -> Option<Entity<AppearanceSettings>> {
        self.account
            .settings
            .as_ref()
            .map(|screen| screen.read(cx).appearance())
    }

    // ---- Privacy. ----

    fn privacy_tab(&self, cx: &App) -> Option<Entity<PrivacySettings>> {
        self.account
            .settings
            .as_ref()
            .map(|screen| screen.read(cx).privacy())
    }

    /// The Privacy section's switch, from the appearance settings it shares a query with.
    fn refresh_privacy(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(tab)) = (self.core(), self.privacy_tab(cx)) else {
            return;
        };
        if !matches!(core.session(), SessionState::SignedIn { .. }) {
            return;
        }
        let mut view = core.privacy();
        if view.state == LoadState::Ready && !view.synced {
            // A server older than the setting: the switch is this device's own.
            view.load_remote_content = self.settings.get().third_party_media;
        } else if view.state == LoadState::Ready && self.media_pending_off() {
            // A refused "off" kept on the device (maybe from an earlier run): off, held, and
            // offered again unless its save is on its way.
            view.load_remote_content = false;
            view.held_off = true;
            view.save_failed = !view.saving;
        }
        tab.update(cx, |tab, cx| tab.set_view(view, cx));
    }

    /// The Privacy switch: it moves at once (`media_apply_third_party`), saves the server setting,
    /// and goes back when the server refuses. `Core::update_appearance` shows the change at once
    /// too, and `ViewChanged { Appearance }` brings the answer back here.
    fn on_privacy(
        &mut self,
        _: &Entity<PrivacySettings>,
        event: &PrivacyEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match *event {
            PrivacyEvent::SetLoadRemoteContent(on) => self.media_set_third_party(on, cx),
            // A refused "off": try it again (pictures stay off meanwhile).
            PrivacyEvent::RetrySave => self.media_set_third_party(false, cx),
            PrivacyEvent::Retry => {
                if let Some(core) = self.core() {
                    core.retry_failed();
                }
            }
        }
    }

    fn on_appearance(
        &mut self,
        _: &Entity<AppearanceSettings>,
        event: &AppearanceEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The zoom is this device's own: it needs no server.
        if let AppearanceEvent::SetZoom(percent) = *event {
            self.set_zoom(percent, cx);
            return;
        }
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        match *event {
            AppearanceEvent::Update(patch) => exec.fire(async move {
                if let Err(error) = core.update_appearance(patch).await {
                    log::warn!("saving the appearance failed: {error}");
                }
            }),
            AppearanceEvent::Retry => core.retry_failed(),
            AppearanceEvent::SetZoom(_) => {}
        }
    }

    // ---- Sessions. ----

    fn sessions_tab(&self, cx: &App) -> Option<Entity<SessionsSettings>> {
        self.account
            .settings
            .as_ref()
            .map(|screen| screen.read(cx).sessions())
    }

    /// Only while the settings page is open: the list is a request of its own.
    fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        let on_settings = self
            .shell
            .as_ref()
            .is_some_and(|shell| matches!(shell.read(cx).nav().current(), Route::Settings { .. }));
        let (Some(core), Some(tab)) = (self.core(), self.sessions_tab(cx)) else {
            return;
        };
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

    fn on_sessions(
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
            SessionsEvent::RevokeOthers => exec.run(
                window,
                cx,
                async move { core.revoke_other_sessions().await },
                move |_, result, _, cx| {
                    let notice = match result {
                        Ok(count) => (
                            Severity::Success,
                            match count {
                                1 => "Signed out 1 other device".to_owned(),
                                count => format!("Signed out {count} other devices"),
                            },
                        ),
                        Err(error) => (
                            Severity::Danger,
                            failure("Couldn't sign the other devices out", &error),
                        ),
                    };
                    tab.update(cx, |tab, cx| tab.set_notice(Some(notice), cx))
                        .ok();
                },
            ),
            SessionsEvent::Retry => core.retry_failed(),
            SessionsEvent::ChangeSignIn { url } => crate::open_url(&url, cx),
        }
    }

    // ---- The desktop app. ----

    fn desktop_tab(&self, cx: &App) -> Option<Entity<DesktopAppSettings>> {
        self.account
            .settings
            .as_ref()
            .map(|screen| screen.read(cx).desktop())
    }

    pub(super) fn refresh_desktop_tab(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.desktop_tab(cx) else {
            return;
        };
        let settings = self.settings.get();
        let registrar = self.config.links.clone();
        let server_url = self
            .services
            .as_ref()
            .and_then(|services| services.backend.server_url())
            .unwrap_or_default();
        let (update, update_enabled, update_note) = self.desktop_update_row();
        let log_dir = crate::logging::logs_dir(&self.config.data_dir);
        let debug_logging = crate::logging::debug_until(&log_dir).is_some();
        let state = DesktopAppState {
            close_to_tray: settings.close_to_tray,
            // What the user chose, or what this build does when they never chose.
            open_links: settings.open_links.unwrap_or_else(|| {
                registrar
                    .as_ref()
                    .is_some_and(|links| links.default_open_links())
            }),
            links: self.account.links,
            server_url,
            server_name: self.server.as_ref().map(|(_, name)| name.clone()),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            server_version: None,
            links_note: registrar.as_ref().and_then(|links| links.note()),
            links_blocked: registrar.as_ref().and_then(|links| links.blocked()),
            update,
            update_enabled,
            auto_update: settings.auto_update,
            update_note,
            log_folder: true,
            debug_logging,
            logs_note: self.account.logs_note.clone(),
        };
        tab.update(cx, |tab, cx| tab.set_state(state, cx));
    }

    /// Asks the OS who opens `semaphore://` links, off the UI thread.
    fn refresh_links(&mut self, cx: &mut Context<Self>) {
        let (Some(registrar), Some(services)) = (self.config.links.clone(), &self.services) else {
            return;
        };
        let asked = services
            .exec
            .handle()
            .spawn_blocking(move || registrar.status());
        cx.spawn(async move |this, cx| {
            let Ok(links) = asked.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.account.links = links;
                this.refresh_desktop_tab(cx);
            })
            .ok();
        })
        .detach();
    }

    /// The Close to Tray setting, from the settings screen, the tray's check box or the menu: save
    /// it, keep the tray's box and the app menu's in step, and redraw the settings screen.
    pub(crate) fn set_close_to_tray(&mut self, on: bool, cx: &mut Context<Self>) {
        self.update_settings(cx, |settings| settings.close_to_tray = on);
        if let Some(tray) = cx
            .try_global::<crate::desktop::DesktopShell>()
            .and_then(|shell| shell.tray())
        {
            tray.set_close_to_tray(on);
        }
        let enabled = self.can_check_for_updates();
        self.install_menu(on, enabled, cx);
        self.refresh_desktop_tab(cx);
    }

    /// "Open semaphore:// links with this app": saved, then carried out on the OS off the UI
    /// thread — registered when on, taken away when off and it was this app's.
    pub(crate) fn set_open_links(&mut self, on: bool, cx: &mut Context<Self>) {
        self.update_settings(cx, |settings| settings.open_links = Some(on));
        let (Some(registrar), Some(services)) = (self.config.links.clone(), &self.services) else {
            self.refresh_desktop_tab(cx);
            return;
        };
        let asked = services
            .exec
            .handle()
            .spawn_blocking(move || registrar.apply(on));
        cx.spawn(async move |this, cx| {
            let Ok(result) = asked.await else {
                return;
            };
            this.update(cx, |this, cx| {
                match result {
                    Ok(links) => this.account.links = links,
                    Err(error) => log::warn!("opening semaphore:// links with this app: {error}"),
                }
                this.refresh_desktop_tab(cx);
            })
            .ok();
        })
        .detach();
    }

    /// "Debug logging": on for 24 hours, or off at once. The logger's level follows immediately;
    /// the switch reads the logs folder's `debug-until` file.
    fn set_debug_logging(&mut self, on: bool, cx: &mut Context<Self>) {
        let dir = crate::logging::logs_dir(&self.config.data_dir);
        match crate::logging::set_debug(&dir, on) {
            Ok(_) => log::info!(
                "debug logging {}",
                if on { "on for 24 hours" } else { "off" }
            ),
            Err(error) => log::warn!(
                "turning debug logging {}: {error}",
                if on { "on" } else { "off" }
            ),
        }
        self.refresh_desktop_tab(cx);
    }

    /// What the export's `about.txt` says: the version, OS, level and debug mode.
    fn logs_about(&self) -> String {
        let debug =
            crate::logging::debug_until(&crate::logging::logs_dir(&self.config.data_dir)).is_some();
        format!(
            "Semaphore Chat {}\nOS: {} {}\nLog level: {}\nDebug logging: {}\n",
            crate::version(),
            std::env::consts::OS,
            std::env::consts::ARCH,
            crate::logging::current_level(),
            if debug { "on" } else { "off" },
        )
    }

    /// "Export logs": asks where to save with the system's save dialog, starting in Downloads,
    /// then writes the zip off the UI thread. If the platform has no dialog, it writes into
    /// Downloads and opens that folder. The outcome is logged and shown under the button.
    fn export_logs(&mut self, cx: &mut Context<Self>) {
        let logs = crate::logging::logs_dir(&self.config.data_dir);
        let downloads = crate::files::downloads_dir();
        let name = crate::logging::export_file_name(std::time::SystemTime::now());
        let about = self.logs_about();
        let prompt = cx.prompt_for_new_path(&downloads, Some(&name));
        cx.spawn(async move |this, cx| {
            let prompt = match prompt.await {
                Ok(Ok(Some(path))) => Ok(path),
                Ok(Ok(None)) => return,
                Ok(Err(error)) => Err(error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            let (path, open_folder) = match prompt {
                Ok(path) => (path, None),
                Err(error) => {
                    log::warn!(
                        "the save dialog for the logs couldn't open: {error}; writing to {}",
                        downloads.display()
                    );
                    if let Err(error) = std::fs::create_dir_all(&downloads) {
                        let message = format!("Couldn't create {}: {error}", downloads.display());
                        log::warn!("exporting logs: {message}");
                        this.update(cx, |this, cx| {
                            this.account.logs_note = Some((Severity::Danger, message));
                            this.refresh_desktop_tab(cx);
                        })
                        .ok();
                        return;
                    }
                    (downloads.join(&name), Some(downloads.clone()))
                }
            };
            let target = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move { crate::logging::export_zip(&logs, &target, &about) })
                .await;
            let (note, open) = match result {
                Ok(()) => {
                    log::info!("exported logs to {}", path.display());
                    (
                        (
                            Severity::Success,
                            format!("Exported logs to {}", path.display()),
                        ),
                        open_folder,
                    )
                }
                Err(error) => {
                    log::warn!("exporting logs to {}: {error}", path.display());
                    (
                        (
                            Severity::Danger,
                            format!("Couldn't export the logs: {error}"),
                        ),
                        None,
                    )
                }
            };
            this.update(cx, |this, cx| {
                this.account.logs_note = Some(note);
                this.refresh_desktop_tab(cx);
            })
            .ok();
            if let Some(folder) = open {
                cx.update(|cx| crate::open_path(&folder, cx));
            }
        })
        .detach();
    }

    fn on_desktop_settings(
        &mut self,
        _: &Entity<DesktopAppSettings>,
        event: &DesktopAppEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match *event {
            DesktopAppEvent::SetCloseToTray(on) => self.set_close_to_tray(on, cx),
            DesktopAppEvent::SetOpenLinks(on) => self.set_open_links(on, cx),
            DesktopAppEvent::CheckForUpdates => self.check_for_updates(cx),
            DesktopAppEvent::SetAutoUpdate(on) => self.set_auto_update(on, cx),
            DesktopAppEvent::OpenLogFolder => {
                // The app's open seam, so tests and rigs record it instead of opening anything.
                let dir = crate::logging::logs_dir(&self.config.data_dir);
                let _ = std::fs::create_dir_all(&dir);
                crate::open_path(&dir, cx);
            }
            DesktopAppEvent::SetDebugLogging(on) => self.set_debug_logging(on, cx),
            DesktopAppEvent::ExportLogs => self.export_logs(cx),
            // Another server: the dialog tests it first (`server.rs`).
            DesktopAppEvent::ChangeServer => self.open_change_server(window, cx),
        }
    }

    // ---- Home and creating a community. ----

    fn home_communities(&self) -> Section<String> {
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

    fn refresh_home(&mut self, cx: &mut Context<Self>) {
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

    fn on_home<T: 'static>(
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
            } => self.shell_navigate(
                Route::Channel {
                    community_id,
                    channel_id,
                },
                cx,
            ),
            HomeEvent::OpenDm { group_id } => self.shell_navigate(
                Route::DirectMessage {
                    dm_group_id: group_id,
                },
                cx,
            ),
            HomeEvent::OpenNotifications => self.toggle_centre(cx),
            HomeEvent::OpenDms => self.shell_navigate(Route::DirectMessages, cx),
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
    fn home_invite_model(
        &self,
        core: &semaphore_core::Core,
        communities: &Section<String>,
    ) -> InviteCardModel {
        let instance = core.instance_permissions();
        let previous = &self.account.invite;
        let mut model = InviteCardModel {
            visible: instance.can_create_invite && !self.settings.get().home_invite_dismissed,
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
    fn show_invite_notice(&mut self, notice: InviteNotice, cx: &mut Context<Self>) {
        let request = ToastRequest::new(notice.text).id(INVITE_NOTICE);
        let request = if notice.failed {
            request.danger()
        } else {
            request.positive()
        };
        self.toasts().show(request, cx);
    }

    fn on_invite_card(&mut self, event: InviteEvent, window: &mut Window, cx: &mut Context<Self>) {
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
                let now = i64::try_from(self.config.clock.now_ms()).unwrap_or(i64::MAX);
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
                self.shell_navigate(
                    Route::Admin {
                        page: AdminPage::Invites,
                    },
                    cx,
                );
            }
            InviteEvent::Dismiss => {
                self.update_settings(cx, |settings| settings.home_invite_dismissed = true);
                self.refresh_home(cx);
            }
        }
    }

    /// The card's link on the clipboard, as the web's `copyToClipboard` does. False when this
    /// session has no server to build the link from.
    fn copy_home_invite(&self, code: &str, cx: &mut Context<Self>) -> bool {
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

    fn on_create_community(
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
                            this.shell_navigate(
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

    // ---- The desktop sign-in banner. ----

    fn desktop_sign_in_banner(
        &self,
        signed_in: &DesktopSignIn,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let message = semaphore_core::wording::new_sign_in(signed_in.ip_address.as_deref());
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
                                                this.open_settings(SettingsTab::Sessions, cx);
                                            })
                                            .ok();
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// The banner's notice, for the rig.
    pub fn desktop_sign_in(&self) -> Option<&DesktopSignIn> {
        self.account.desktop_sign_in.as_ref()
    }
}

use semaphore_ui::theme::SemTheme as _;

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

/// The voice tab's values, from the local settings.
pub fn voice_state(voice: &crate::settings::VoiceSettings) -> VoiceVideoState {
    VoiceVideoState {
        processing: Processing {
            echo_cancellation: voice.echo_cancellation,
            noise_suppression: voice.noise_suppression,
            auto_gain: voice.auto_gain,
        },
        mic_quality: match voice.mic_quality {
            MicQuality::Standard => semaphore_ui::settings::MicQuality::Standard,
            MicQuality::High => semaphore_ui::settings::MicQuality::High,
            MicQuality::Music => semaphore_ui::settings::MicQuality::Music,
        },
        input_mode: match voice.input_mode {
            InputMode::VoiceActivity { threshold } => {
                semaphore_ui::settings::InputMode::VoiceActivity { threshold }
            }
            InputMode::PushToTalk => semaphore_ui::settings::InputMode::PushToTalk,
        },
        ptt_key: voice.push_to_talk_key.clone(),
        input_device: voice.input_device.clone(),
        output_device: voice.output_device.clone(),
        camera: voice.camera_device.clone(),
        share: ShareQuality {
            resolution: voice.screen_share.resolution.resolution(),
            fps: voice.screen_share.fps,
            audio: voice.screen_share.audio,
        },
        openh264: voice.openh264,
        video_encoder: voice.video_encoder.clone(),
        soundboard_volume: voice.soundboard_volume,
    }
}

/// The voice tab's values, into the local settings.
pub fn apply_voice_state(voice: &mut crate::settings::VoiceSettings, state: &VoiceVideoState) {
    voice.echo_cancellation = state.processing.echo_cancellation;
    voice.noise_suppression = state.processing.noise_suppression;
    voice.auto_gain = state.processing.auto_gain;
    voice.mic_quality = match state.mic_quality {
        semaphore_ui::settings::MicQuality::Standard => MicQuality::Standard,
        semaphore_ui::settings::MicQuality::High => MicQuality::High,
        semaphore_ui::settings::MicQuality::Music => MicQuality::Music,
    };
    voice.input_mode = match state.input_mode {
        semaphore_ui::settings::InputMode::VoiceActivity { threshold } => {
            InputMode::VoiceActivity { threshold }
        }
        semaphore_ui::settings::InputMode::PushToTalk => InputMode::PushToTalk,
    };
    voice.push_to_talk_key = state.ptt_key.clone();
    voice.input_device = state.input_device.clone();
    voice.output_device = state.output_device.clone();
    voice.camera_device = state.camera.clone();
    voice.screen_share.resolution = share_size(state.share.resolution);
    voice.screen_share.fps = state.share.fps;
    voice.screen_share.audio = state.share.audio;
    voice.openh264 = state.openh264;
    voice.video_encoder = state.video_encoder.clone();
    voice.soundboard_volume = state.soundboard_volume.min(100);
}

fn share_size(resolution: ShareResolution) -> ShareSize {
    ShareSize::ALL
        .into_iter()
        .find(|size| size.resolution() == resolution)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::VoiceSettings;
    use core::prelude::v1::test;

    #[test]
    fn the_voice_tab_round_trips_through_the_settings() {
        let mut voice = VoiceSettings {
            input_device: Some("mic".into()),
            camera_device: Some("cam".into()),
            input_mode: InputMode::VoiceActivity { threshold: 40 },
            mic_quality: MicQuality::Standard,
            push_to_talk_key: Some("f13".into()),
            openh264: false,
            video_encoder: Some("vaapi:/dev/dri/renderD128".into()),
            ..VoiceSettings::default()
        };
        voice.screen_share.resolution = ShareSize::P720;
        let state = voice_state(&voice);
        assert_eq!(
            state.input_mode,
            semaphore_ui::settings::InputMode::VoiceActivity { threshold: 40 }
        );
        assert_eq!(state.share.resolution, ShareResolution::P720);
        let mut back = VoiceSettings::default();
        apply_voice_state(&mut back, &state);
        assert_eq!(back, voice);
        let ptt = VoiceVideoState {
            input_mode: semaphore_ui::settings::InputMode::PushToTalk,
            ..state
        };
        apply_voice_state(&mut back, &ptt);
        assert_eq!(back.input_mode, InputMode::PushToTalk);
    }
}
