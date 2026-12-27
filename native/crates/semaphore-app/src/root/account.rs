//! The settings page (`Route::Settings { tab }`), one `SettingsScreen` per session: notifications
//! (W2's section, unchanged), voice and video (the local settings, applied to the engine at once),
//! appearance (`Core::appearance`, drawn by the whole app as soon as it's read) and the desktop app
//! (close to tray, `semaphore://` links, link preview images).
//!
//! What belongs to one server (profiles, sessions, Home, creating a community, the new sign-in
//! banner) is in `server_account.rs`.

use super::AppRoot;
use crate::settings::{InputMode, MicQuality, ShareSize};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::CoreEvent;
use semaphore_core::model::{
    LoadState, SessionState, ShareResolution, ViewKey, local_replay_minutes,
};
use semaphore_ui::kit::Severity;
use semaphore_ui::nav::Route;
use semaphore_ui::settings::{
    AppearanceEvent, AppearanceSettings, CameraTestEvent, DesktopAppEvent, DesktopAppSettings,
    DesktopAppState, DeviceLists, DeviceOption, EncoderOption, LinkHandler, PrivacyEvent,
    PrivacySettings, Processing, ReplayRate, SettingsScreen, SettingsShellEvent, SettingsTab,
    ShareQuality, VoiceLimits, VoiceSettingsEvent, VoiceVideoSettings, VoiceVideoState,
};
use std::sync::Arc;

/// How often the mic test's meter is fed while a test runs.
const MIC_TEST_POLL: std::time::Duration = std::time::Duration::from_millis(50);
/// How often the camera test looks for preview frames while a test runs.
const CAMERA_TEST_POLL: std::time::Duration = std::time::Duration::from_millis(50);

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
    _subscriptions: Vec<Subscription>,
}

impl AppRoot {
    /// The session's account screens, with the shell.
    pub(super) fn build_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let screen = cx.new(|cx| SettingsScreen::new(window, cx));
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
        self.account = Account {
            _subscriptions: vec![
                cx.subscribe_in(&screen, window, Self::on_settings_shell),
                cx.subscribe_in(&voice, window, Self::on_voice_settings),
                cx.subscribe_in(&appearance, window, Self::on_appearance),
                cx.subscribe_in(&privacy, window, Self::on_privacy),
                cx.subscribe_in(&screen.read(cx).language(), window, Self::on_language),
                cx.subscribe_in(&desktop, window, Self::on_desktop_settings),
            ],
            settings: Some(screen),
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
        self.push_settings_servers(cx);
        let invite_dismissed = self.settings.get().home_invite_dismissed;
        self.server_root.update(cx, |server, cx| {
            server.build_account(sessions, invite_dismissed, window, cx)
        });
    }

    /// Signed out: nothing of this session's account stays.
    pub(super) fn drop_account(&mut self) {
        self.account = Account::default();
    }

    pub(super) fn account_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        self.server_root
            .update(cx, |server, cx| server.account_on_core(event, cx));
        match event {
            CoreEvent::ViewChanged {
                view: ViewKey::Appearance,
            } => self.refresh_appearance(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::Dictionary,
            } => self.refresh_dictionary(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::Session,
            } => {
                let limit = self.clip_limit(cx);
                if let Some(tab) = self.voice_tab(cx) {
                    tab.update(cx, |tab, cx| tab.set_replay_limit(limit, cx));
                }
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
        if let Route::Settings { tab } = route
            && let Some(screen) = self.account.settings.clone()
            && screen.read(cx).tab() != *tab
        {
            screen.update(cx, |screen, cx| screen.set_tab(*tab, cx));
        }
        let max_file_bytes = self.max_file_bytes();
        let opened = self.server_root.update(cx, |server, cx| {
            server.account_navigated(route, max_file_bytes, window, cx)
        });
        if let Some(opened) = opened {
            let players = self.players.clone();
            self.server_root.update(cx, |server, cx| {
                server.replay_profile_opened(
                    &opened.page,
                    &opened.user_id,
                    opened.own,
                    players,
                    window,
                    cx,
                )
            });
        }
        // Another device may have changed it since it was read.
        if matches!(
            route,
            Route::Settings {
                tab: SettingsTab::Privacy
            }
        ) && self.has_local_replays(cx)
            && let Some(core) = self.core(cx)
        {
            core.refresh_replay_voice_setting();
            self.refresh_privacy(cx);
        }
        match route {
            Route::Settings { .. } => self.refresh_device_tabs(window, cx),
            Route::Invite { invite_code } => self.signed_in_invite(invite_code, window, cx),
            _ => {}
        }
    }

    /// This device's settings into the tabs that show them: every server has a screen of its
    /// own, and a change on one leaves the others behind.
    pub(super) fn refresh_device_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_voice_tab(window, cx);
        self.refresh_desktop_tab(cx);
        self.refresh_links(cx);
        self.refresh_language_tab(cx);
        if let Some(tab) = self.appearance_tab(cx) {
            let percent = self.settings().zoom_percent;
            tab.update(cx, |tab, cx| tab.set_zoom(percent, window, cx));
        }
    }

    /// The session's settings screen, once built.
    pub(super) fn account_settings(&self) -> Option<Entity<SettingsScreen>> {
        self.account.settings.clone()
    }

    /// The middle column for the routes this module owns, and the server's account routes.
    pub(super) fn account_content(&self, route: &Route, cx: &App) -> Option<AnyElement> {
        match route {
            Route::Settings { .. } => self
                .account
                .settings
                .clone()
                .map(IntoElement::into_any_element),
            Route::Invite { invite_code } => self.signed_in_invite_element(invite_code),
            _ => self.server_root.read(cx).account_content(route),
        }
    }

    pub(super) fn shell_navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| shell.navigate(route, cx));
        }
    }

    pub(super) fn shell_back(&mut self, cx: &mut Context<Self>) {
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| shell.go_back(cx));
        }
    }

    /// Opens the settings page on `tab`.
    pub fn open_settings(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.shell_navigate(Route::Settings { tab }, cx);
    }

    // ---- Profiles. ----

    // ---- Settings. ----

    fn on_settings_shell(
        &mut self,
        _: &Entity<SettingsScreen>,
        event: &SettingsShellEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SettingsShellEvent::OpenServer { server, page } => {
                self.open_server_settings(server, *page, window, cx)
            }
            SettingsShellEvent::AddServer => self.open_add_server(None, None, window, cx),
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
        // The Replay length setting is there only while replays are recorded here.
        let rate = self
            .services(cx)
            .and_then(|services| services.local_replays.clone())
            .map(|_| replay_rate as ReplayRate);
        let limit = self.clip_limit(cx);
        tab.update(cx, |tab, cx| {
            tab.set_local_replay(rate, cx);
            tab.set_replay_limit(limit, cx);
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

    /// The largest clip this server takes from this computer, once it has said.
    pub(super) fn clip_limit(&self, cx: &App) -> Option<u64> {
        let core = self.core(cx)?;
        core.takes_clip_uploads().then(|| core.max_clip_bytes())?
    }

    /// [`Self::clip_limit`] of the server the call is on.
    pub(super) fn call_clip_limit(&self, cx: &App) -> Option<u64> {
        let core = self.call_core(cx)?;
        core.takes_clip_uploads().then(|| core.max_clip_bytes())?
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

    /// The length and share quality that recordings on this computer go by.
    pub(super) fn apply_replay_settings(&self, cx: &App) {
        if let Some(replays) = self
            .services(cx)
            .and_then(|services| services.local_replays.clone())
        {
            replays.apply_settings(&self.settings.get().voice);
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
                // The app's setting: every server's core hears it.
                for (_, core) in self.cores(cx) {
                    core.set_soundboard_volume(u32::from(
                        self.settings.get().voice.soundboard_volume,
                    ));
                    core.set_entrance_sounds_on(self.settings.get().voice.entrance_sounds);
                }
                self.sync_openh264(cx);
                if let Some(voice) = &self.voice {
                    voice.apply_settings(&self.settings.get().voice);
                }
                self.apply_replay_settings(cx);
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
        let Some(core) = self.core(cx) else {
            return;
        };
        if !matches!(core.session(), SessionState::SignedIn { .. }) {
            return;
        }
        let view = core.appearance();
        // With several servers the page shows, and the app looks like, one account's.
        let look = match self.look_core(cx) {
            Some(other) if !Arc::ptr_eq(&other, &core) => other.appearance(),
            _ => view.clone(),
        };
        if let Some(tab) = self.appearance_tab(cx) {
            let look = look.clone();
            tab.update(cx, |tab, cx| tab.set_view(look, cx));
        }
        self.refresh_privacy(cx);
        // The one switch for pictures from other sites: the server's, so every client gates the
        // same content; off until it has answered for this account, and off if it can't be read.
        // Off drops what was kept and stops every fetch (`media_apply_third_party`).
        let remote = super::media::remote_content_allowed(&view, self.media_pending_off(cx));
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
            .media(cx)
            .is_some_and(|media| media.previews.allowed() != remote)
        {
            self.media_apply_third_party(remote, cx);
        }
        if view.state == LoadState::Ready {
            self.media_settle_pending_off(cx);
        }
        if look.state != LoadState::Ready {
            return;
        }
        let system = semaphore_ui::theme::system_mode(cx);
        let choice = semaphore_ui::settings::theme_input(&look.appearance, system);
        let picked = semaphore_ui::settings::picked_themes(&look.appearance);
        if cx.try_global::<semaphore_ui::theme::PickedThemes>() != Some(&picked) {
            cx.set_global(picked);
            cx.refresh_windows();
        }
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
        let (Some(core), Some(tab)) = (self.core(cx), self.privacy_tab(cx)) else {
            return;
        };
        if !matches!(core.session(), SessionState::SignedIn { .. }) {
            return;
        }
        let mut view = core.privacy();
        if view.state == LoadState::Ready && self.media_pending_off(cx) {
            // A refused "off" kept on the device (maybe from an earlier run): off, held, and
            // offered again unless its save is on its way.
            view.load_remote_content = false;
            view.held_off = true;
            view.save_failed = !view.saving;
        }
        let voice = self
            .has_local_replays(cx)
            .then(|| core.replay_voice_setting());
        tab.update(cx, |tab, cx| {
            tab.set_view(view, cx);
            if let Some(voice) = voice {
                tab.set_replay_voice(voice, cx);
            }
        });
    }

    /// Replays are recorded on this computer: their notice and settings are shown.
    pub(super) fn has_local_replays(&self, cx: &App) -> bool {
        self.services(cx)
            .is_some_and(|services| services.local_replays.is_some())
    }

    /// The Privacy switch: it moves at once (`media_apply_third_party`), saves the server setting,
    /// and goes back when the server refuses. `Core::update_appearance` shows the change at once
    /// too, and `ViewChanged { Appearance }` brings the answer back here.
    fn on_privacy(
        &mut self,
        _: &Entity<PrivacySettings>,
        event: &PrivacyEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match *event {
            PrivacyEvent::SetLoadRemoteContent(on) => self.media_set_third_party(on, cx),
            // A refused "off": try it again (pictures stay off meanwhile).
            PrivacyEvent::RetrySave => self.media_set_third_party(false, cx),
            PrivacyEvent::Retry => {
                if let Some(core) = self.core(cx) {
                    core.retry_failed();
                }
            }
            PrivacyEvent::SetKeepVoiceOut(on) => {
                if let (Some(core), Some(services)) = (self.core(cx), self.services(cx)) {
                    // The choice is taken here, so saves go in the order of the presses. Core
                    // says how it went through the setting itself.
                    let save = core.set_keep_voice_out_of_replays(on);
                    services.exec.run(window, cx, save, |_, _, _, _| {});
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
            self.look_core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return;
        };
        match event {
            AppearanceEvent::Update(patch) => {
                let patch = patch.clone();
                exec.fire(async move {
                    if let Err(error) = core.update_appearance(patch).await {
                        log::warn!("saving the appearance failed: {error}");
                    }
                })
            }
            AppearanceEvent::RetrySave => exec.fire(async move {
                if let Err(error) = core.retry_appearance_save().await {
                    log::warn!("saving the appearance failed: {error}");
                }
            }),
            AppearanceEvent::Retry => core.retry_failed(),
            AppearanceEvent::SetZoom(_) => {}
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
            .services(cx)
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
        let (Some(registrar), Some(services)) = (self.config.links.clone(), self.services(cx))
        else {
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
        let (Some(registrar), Some(services)) = (self.config.links.clone(), self.services(cx))
        else {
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
            DesktopAppEvent::AddServer => self.open_add_server(None, None, window, cx),
            DesktopAppEvent::RenameServer => {
                let id = self.server_id(cx);
                self.server_action(&id, semaphore_ui::shell::ServerAction::Rename, window, cx)
            }
            DesktopAppEvent::RemoveServer => {
                let id = self.server_id(cx);
                self.open_remove_server(&id, window, cx)
            }
        }
    }
}

/// What a share at this quality records, for the Replay length line.
fn replay_rate(share: &ShareQuality) -> Option<u64> {
    crate::local_replays::quality_bits(share.resolution, share.fps, share.audio)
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
        entrance_sounds: voice.entrance_sounds,
        replay_minutes: voice.replay_minutes,
        record_voices: voice.record_voices,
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
    voice.entrance_sounds = state.entrance_sounds;
    voice.replay_minutes = local_replay_minutes(u64::from(state.replay_minutes));
    voice.record_voices = state.record_voices;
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
            replay_minutes: 20,
            record_voices: false,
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
