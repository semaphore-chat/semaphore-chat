//! W3-ui-settings: the settings shell and its tabs (notifications, voice and video, appearance,
//! privacy, sessions, desktop app), from `pages/SettingsPage.tsx` and `components/Settings/`. Reads
//! `NotificationSettingsView`, `AppearanceView`, `PrivacyView`, `SessionsView` and the app's local
//! settings.
//!
//! - `SettingsScreen`: the nav column and the open tab (a list to tap into on a phone). It creates
//!   every tab and hands them out, so the owner feeds each one and listens to it.
//! - `VoiceVideoSettings` (`AudioVideoSettingsPanel.tsx`): input mode and the push-to-talk key,
//!   processing, mic quality, devices, the mic test meter, the camera test and its preview, and
//!   screen share quality. Every change goes out at once as the whole new `VoiceVideoState`; there
//!   is no Save.
//! - `AppearanceSettings` (the appearance card in `SettingsPage.tsx`): dark or light, the accent,
//!   the intensity, and a live preview.
//! - `PrivacySettings` (`PrivacySection.tsx`): "Load pictures and previews from other sites", stored
//!   with the appearance settings and saved through core.
//! - `SessionsSettings` (`SessionsSettings.tsx`): this account's signed-in devices.
//! - `DesktopAppSettings`: close to tray, the `semaphore://` link handler, the server and the
//!   versions.
//!
//! Like every view here they emit what the user asked for; the owner calls core.

pub(crate) mod appearance;
mod camera_test;
mod desktop;
mod e2ee;
#[cfg(any(test, feature = "stories"))]
pub(crate) mod e2ee_fixtures;
#[cfg(test)]
mod e2ee_recovery_tests;
mod e2ee_rows;
#[cfg(feature = "stories")]
mod e2ee_stories;
#[cfg(test)]
mod e2ee_tests;
pub mod key_capture;
mod language;
mod notice;
mod privacy;
mod server_dialogs;
mod sessions;
mod shell;
mod show_code;
#[cfg(feature = "stories")]
pub(crate) mod stories;
#[cfg(test)]
mod tests;
mod voice;

pub use appearance::{accent_name, base_presets, input_of, picked_themes, theme_input};
pub use camera_test::{CameraTestEvent, CameraTestState};
pub use e2ee::{
    E2eeScreens, E2eeTap, E2eeUiEvent, MadeKey, PRESS_GUARD, Secret, SignOutChoice, SignOutDialog,
    SignOutEvent,
};
pub use key_capture::{Capture, ptt_key_from, ptt_key_label};
pub use language::{LanguageEvent, LanguageSettings, LanguageState};
pub use notice::{SettingsNotice, settings_notice};
pub use privacy::REMOTE_CONTENT_DESCRIPTION;
pub use server_dialogs::{
    ChooseServerDialog, ChooseServerEvent, REMOVE_NOT_HEARD, REMOVE_UNREACHABLE,
    RemoveServerDialog, RemoveServerEvent, ServerNameDialog, ServerNameEvent, remove_server_text,
};
pub use sessions::{session_details, session_device_name};
pub use shell::SettingsNav;
pub use show_code::ShowCodeEvent;
pub use voice::{ReplayRate, mic_quality_label, share_size_label};

use crate::kit::ServerMark;
use crate::kit::Severity;
use crate::messages::TimeFormat;
use crate::notifications::NotificationSettingsSection;
use crate::panel::PanelClock;
use gpui_kit::component::select::SelectState;
use gpui_kit::component::slider::SliderState;
use gpui_kit::*;
use semaphore_core::model::{
    AppearancePatch, AppearanceView, LoadState, PrivacyView, ReplayVoiceSetting, SessionsView,
    ShareResolution, SignInMethodsView, ThemeMode,
};
use semaphore_core::servers::ServerId;
use std::sync::Arc;

type Choices = Entity<SelectState<Vec<SharedString>>>;

// ---- The shell. ----

/// The settings tabs, in the order the nav shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SettingsTab {
    #[default]
    Notifications,
    VoiceVideo,
    Appearance,
    Privacy,
    Language,
    Sessions,
    DesktopApp,
}

impl SettingsTab {
    /// With several servers, the app's own pages and each server's.
    pub const APP: [SettingsTab; 4] = [
        Self::VoiceVideo,
        Self::Appearance,
        Self::Language,
        Self::DesktopApp,
    ];
    pub const SERVER: [SettingsTab; 3] = [Self::Notifications, Self::Privacy, Self::Sessions];

    pub const ALL: [SettingsTab; 7] = [
        Self::Notifications,
        Self::VoiceVideo,
        Self::Appearance,
        Self::Privacy,
        Self::Language,
        Self::Sessions,
        Self::DesktopApp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Notifications => "Notifications",
            Self::VoiceVideo => "Voice & video",
            Self::Appearance => "Appearance",
            Self::Privacy => "Privacy",
            Self::Language => "Language",
            Self::Sessions => "Sessions",
            Self::DesktopApp => "Desktop app",
        }
    }

    /// The nav row's id is `settings-tab-<key>`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Notifications => "notifications",
            Self::VoiceVideo => "voice",
            Self::Appearance => "appearance",
            Self::Privacy => "privacy",
            Self::Language => "language",
            Self::Sessions => "sessions",
            Self::DesktopApp => "desktop",
        }
    }
}

/// A server's page in the settings list, while there are two or more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerPage {
    /// Your profile there.
    Profile,
    /// One of [`SettingsTab::SERVER`].
    Tab(SettingsTab),
    /// Its sign-in screen, when it is signed out.
    SignIn,
    /// "Name and address".
    Name,
    /// "Remove this server".
    Remove,
}

/// One server's group in the settings list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsServer {
    pub id: ServerId,
    pub mark: ServerMark,
    pub username: Option<String>,
    /// "Reconnecting" or "Signed out"; nothing when all is well.
    pub state: Option<String>,
    pub signed_in: bool,
}

/// The settings list with several servers: what belongs to the app, then a group per server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsServers {
    /// The server whose pages this screen holds.
    pub current: ServerId,
    pub servers: Vec<SettingsServer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsShellEvent {
    /// A server's page was picked that this screen doesn't hold: another server's, your
    /// profile or a sign-in. The owner shows that server and opens it there.
    OpenServer { server: ServerId, page: ServerPage },
    /// "Add a server", at the foot of the grouped list.
    AddServer,
    /// The user picked a tab: the owner keeps it in the route.
    TabChanged(SettingsTab),
    /// The close button: the owner leaves the route.
    Close,
}

pub struct SettingsScreen {
    tab: SettingsTab,
    /// On a phone: a tab is open, rather than the list of them.
    phone_open: bool,
    notifications: Entity<NotificationSettingsSection>,
    voice: Entity<VoiceVideoSettings>,
    appearance: Entity<AppearanceSettings>,
    privacy: Entity<PrivacySettings>,
    language: Entity<LanguageSettings>,
    sessions: Entity<SessionsSettings>,
    desktop: Entity<DesktopAppSettings>,
    /// Beside a phone's width, the nav drawn in the shell's left island (as the web's settings
    /// list), and this screen only the open tab in the centre island. `None` draws both here.
    sidebar_nav: Option<Entity<SettingsNav>>,
    /// The groups of the list, while there are two or more servers.
    servers: Option<SettingsServers>,
}

impl EventEmitter<SettingsShellEvent> for SettingsScreen {}

impl SettingsScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            tab: SettingsTab::Notifications,
            phone_open: false,
            notifications: cx.new(|cx| NotificationSettingsSection::new(window, cx)),
            voice: cx.new(|cx| VoiceVideoSettings::new(window, cx)),
            appearance: cx.new(|cx| AppearanceSettings::new(window, cx)),
            privacy: cx.new(PrivacySettings::new),
            language: cx.new(|cx| LanguageSettings::new(window, cx)),
            sessions: cx.new(SessionsSettings::new),
            desktop: cx.new(DesktopAppSettings::new),
            sidebar_nav: None,
            servers: None,
        }
    }

    /// The nav for the shell's left island, from now on drawn there rather than beside the open
    /// tab (a phone still draws its list of tabs here: it has no left island beside the centre).
    pub fn sidebar_nav(&mut self, cx: &mut Context<Self>) -> Entity<SettingsNav> {
        if let Some(nav) = &self.sidebar_nav {
            return nav.clone();
        }
        let screen = cx.entity();
        let nav = cx.new(|cx| SettingsNav::new(screen, cx));
        self.sidebar_nav = Some(nav.clone());
        cx.notify();
        nav
    }

    /// The route's tab. On a phone this opens it, rather than showing the list.
    pub fn set_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        if tab == SettingsTab::Appearance && self.tab != tab {
            self.appearance.update(cx, |page, cx| page.reopened(cx));
        }
        self.tab = tab;
        self.phone_open = true;
        cx.notify();
    }

    pub fn tab(&self) -> SettingsTab {
        self.tab
    }

    /// Several servers: the list is grouped, and the Appearance page says whose it follows.
    pub fn set_servers(&mut self, servers: Option<SettingsServers>, cx: &mut Context<Self>) {
        if self.servers != servers {
            self.servers = servers;
            cx.notify();
        }
    }

    pub fn servers(&self) -> Option<&SettingsServers> {
        self.servers.as_ref()
    }

    pub fn notifications(&self) -> Entity<NotificationSettingsSection> {
        self.notifications.clone()
    }

    pub fn voice(&self) -> Entity<VoiceVideoSettings> {
        self.voice.clone()
    }

    pub fn appearance(&self) -> Entity<AppearanceSettings> {
        self.appearance.clone()
    }

    pub fn privacy(&self) -> Entity<PrivacySettings> {
        self.privacy.clone()
    }

    pub fn language(&self) -> Entity<LanguageSettings> {
        self.language.clone()
    }

    pub fn sessions(&self) -> Entity<SessionsSettings> {
        self.sessions.clone()
    }

    pub fn desktop(&self) -> Entity<DesktopAppSettings> {
        self.desktop.clone()
    }
}

// ---- Voice and video. ----

/// The browser-style processing switches. All on by default, as the web.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Processing {
    pub echo_cancellation: bool,
    pub noise_suppression: bool,
    pub auto_gain: bool,
}

impl Default for Processing {
    fn default() -> Self {
        Self {
            echo_cancellation: true,
            noise_suppression: true,
            auto_gain: true,
        }
    }
}

/// `MIC_QUALITY_OPTIONS` in `utils/voiceQuality.ts`; High is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MicQuality {
    Standard,
    #[default]
    High,
    Music,
}

impl MicQuality {
    pub const ALL: [MicQuality; 3] = [Self::Standard, Self::High, Self::Music];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    /// The mic is open while unmuted, gated below `threshold` (0..=100; 0 = most sensitive).
    VoiceActivity { threshold: u8 },
    /// The mic is open while the push-to-talk key is held.
    PushToTalk,
}

impl Default for InputMode {
    fn default() -> Self {
        Self::VoiceActivity { threshold: 0 }
    }
}

/// How a screen share is sent: today's voice settings dialog's choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareQuality {
    pub resolution: ShareResolution,
    /// 15, 30 or 60.
    pub fps: u32,
    /// Share the system's audio too.
    pub audio: bool,
}

impl Default for ShareQuality {
    fn default() -> Self {
        Self {
            resolution: ShareResolution::P1080,
            fps: 30,
            audio: true,
        }
    }
}

/// What the voice and video tab shows and edits. The owner keeps it in the app's local settings
/// and applies it to the media engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceVideoState {
    pub processing: Processing,
    pub mic_quality: MicQuality,
    pub input_mode: InputMode,
    /// A GPUI key name such as `"f13"` or `"space"` (see `key_capture`); `None` until one is set.
    pub ptt_key: Option<String>,
    /// A `DeviceOption::id`; `None` = the system default.
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub camera: Option<String>,
    pub share: ShareQuality,
    /// Fetch Cisco's OpenH264 where this computer has no H.264 encoder of its own (on by default
    /// in the app's settings).
    pub openh264: bool,
    /// Settings › Voice & video › Video encoder: the encoder's stable id, or `None` for Automatic.
    pub video_encoder: Option<String>,
    /// How loud soundboard sounds play here, 0 (off) to 100.
    pub soundboard_volume: u8,
    /// Whether the sounds people picked for when they join play here.
    pub entrance_sounds: bool,
    /// How long a replay recorded on this computer keeps, in minutes.
    pub replay_minutes: u32,
    /// Whether a replay recorded on this computer holds voices.
    pub record_voices: bool,
}

impl Default for VoiceVideoState {
    fn default() -> Self {
        Self {
            processing: Processing::default(),
            mic_quality: MicQuality::default(),
            input_mode: InputMode::default(),
            ptt_key: None,
            input_device: None,
            output_device: None,
            camera: None,
            share: ShareQuality::default(),
            openh264: false,
            video_encoder: None,
            soundboard_volume: 100,
            entrance_sounds: true,
            replay_minutes: semaphore_core::model::LOCAL_REPLAY_DEFAULT_MINUTES,
            record_voices: true,
        }
    }
}

/// One encoder the Video encoder setting offers: the id the app stores, and its plain name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EncoderOption {
    pub id: String,
    pub label: String,
}

/// Where Cisco's OpenH264 stands, for the voice tab's line under its switch.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Openh264Status {
    /// The setting is off, and nothing was loaded.
    #[default]
    Off,
    /// The setting is off, but the library loaded earlier stays until the app restarts.
    OffUntilRestart,
    /// The OS encodes H.264 itself (its encoder's name): nothing is downloaded.
    NotNeeded(SharedString),
    /// Cisco publishes no build for this OS and processor.
    Unavailable,
    /// Looking at the copy already downloaded.
    Checking,
    Downloading {
        percent: u8,
    },
    Ready {
        version: SharedString,
    },
    /// Why it isn't ready; it is tried again when the setting is turned back on, or at the next
    /// start.
    Failed {
        reason: SharedString,
    },
}

impl Openh264Status {
    /// The line the voice tab shows.
    pub fn line(&self) -> String {
        match self {
            Self::Off => "Off: nothing is downloaded.".into(),
            Self::OffUntilRestart => {
                "Off. The copy already loaded is used until the app restarts.".into()
            }
            Self::NotNeeded(encoder) => {
                format!("Not needed: {encoder} encodes H.264 on this computer.")
            }
            Self::Unavailable => "Cisco publishes no OpenH264 for this computer.".into(),
            Self::Checking => "Checking the downloaded copy…".into(),
            Self::Downloading { percent } => format!("Downloading from Cisco… {percent}%"),
            Self::Ready { version } => format!("OpenH264 {version} is ready."),
            Self::Failed { reason } => format!(
                "Not ready: {reason}. It is tried again at the next start, or when this is \
                 turned off and on."
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceOption {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// The media engine's devices (`devices()`, `cameras()`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceLists {
    pub state: LoadState,
    pub inputs: Vec<DeviceOption>,
    pub outputs: Vec<DeviceOption>,
    pub cameras: Vec<DeviceOption>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceSettingsEvent {
    /// Any change, at once: the owner saves it and applies it.
    Changed(VoiceVideoState),
    /// "Test": the owner opens the mic and feeds `set_mic_level`.
    StartMicTest,
    /// "Stop": the owner closes it and calls `set_mic_level(None)`.
    StopMicTest,
    /// "Test camera": the owner opens the selected camera and feeds `camera_test_event(Frame)`.
    StartCameraTest,
    /// "Stop": the owner closes the camera and sends `camera_test_event(Stop)`.
    StopCameraTest,
    PlayTestSound,
    /// The refresh button, or Try again after the device list failed.
    RefreshDevices,
}

/// What this build can't do yet, said in the tab where it would be. `None` = it can.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VoiceLimits {
    /// In place of the mic test's button and meter.
    pub mic_test: Option<SharedString>,
}

pub struct VoiceVideoSettings {
    state: VoiceVideoState,
    openh264: Openh264Status,
    limits: VoiceLimits,
    devices: DeviceLists,
    mic_level: Option<f32>,
    /// The camera test's state, and where its picture is drawn.
    camera_test: CameraTestState,
    camera_published: bool,
    frames: Option<Arc<crate::voice::VideoFrames>>,
    /// The voice-activity threshold to go back to after push to talk.
    last_threshold: u8,
    capturing: bool,
    capture_focus: FocusHandle,
    quality: Choices,
    input: Choices,
    output: Choices,
    camera: Choices,
    /// The Video encoder field's rows: Automatic, then each encoder.
    encoder: Choices,
    /// The encoders this machine listed, in the field's order after Automatic.
    encoder_options: Vec<EncoderOption>,
    /// Each device select's rows: the label shown, and the device it stands for (`None` = the
    /// system default).
    input_rows: Vec<voice::DeviceRow>,
    output_rows: Vec<voice::DeviceRow>,
    camera_rows: Vec<voice::DeviceRow>,
    threshold: Entity<SliderState>,
    soundboard: Entity<SliderState>,
    /// What a share at a quality records; `Some` only while replays are recorded here.
    replay_rate: Option<ReplayRate>,
    replay_limit: Option<u64>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<VoiceSettingsEvent> for VoiceVideoSettings {}

impl VoiceVideoSettings {
    /// The push-to-talk key box is waiting for a new key: every key belongs to it, the current
    /// push-to-talk key included.
    pub fn capturing(&self) -> bool {
        self.capturing
    }
}

// ---- Appearance. ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppearanceEvent {
    /// One pick: `Core::update_appearance(patch)`, which shows it at once.
    Update(AppearancePatch),
    /// The settings failed to load and the user asked again: `Core::retry_failed`.
    Retry,
    /// A refused change: `Core::retry_appearance_save`.
    RetrySave,
    /// A step picked in "Zoom", in percent. This device's own: it needs no server.
    SetZoom(u16),
}

pub struct AppearanceSettings {
    view: AppearanceView,
    /// With several servers: whose account the colors follow.
    note: Option<SharedString>,
    zoom_percent: u16,
    zoom: Entity<SelectState<Vec<SharedString>>>,
    _zoom_changes: Subscription,
    /// The custom color fields, dark then light.
    custom: [appearance::CustomFields; 2],
    /// The grid on top while the system isn't followed; `None` until the page is next drawn,
    /// then the mode in use. A tile that switches the mode leaves it, so nothing moves under
    /// the pointer.
    grid_top: Option<ThemeMode>,
    _custom_changes: Vec<Subscription>,
}

impl EventEmitter<AppearanceEvent> for AppearanceSettings {}

impl AppearanceSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let zoom = crate::kit::select_state(
            crate::zoom::ZOOM_STEPS
                .into_iter()
                .map(appearance::zoom_label)
                .collect(),
            appearance::zoom_row(crate::zoom::DEFAULT_ZOOM),
            window,
            cx,
        );
        let changes = cx.subscribe_in(&zoom, window, Self::on_zoom);
        let (dark, dark_changes) = appearance::CustomFields::new(ThemeMode::Dark, window, cx);
        let (light, light_changes) = appearance::CustomFields::new(ThemeMode::Light, window, cx);
        Self {
            custom: [dark, light],
            grid_top: None,
            _custom_changes: dark_changes.into_iter().chain(light_changes).collect(),
            view: AppearanceView::default(),
            note: None,
            zoom_percent: crate::zoom::DEFAULT_ZOOM,
            zoom,
            _zoom_changes: changes,
        }
    }

    /// A line over the page: with several servers, whose account it shows.
    pub fn set_note(&mut self, note: Option<SharedString>, cx: &mut Context<Self>) {
        if self.note != note {
            self.note = note;
            cx.notify();
        }
    }

    /// Shows the app's zoom, as saved on this device.
    pub fn set_zoom(&mut self, percent: u16, window: &mut Window, cx: &mut Context<Self>) {
        self.zoom_percent = crate::zoom::nearest(percent);
        let row = appearance::zoom_row(self.zoom_percent);
        self.zoom.update(cx, |select, cx| {
            select.set_selected_index(
                row.map(|row| gpui_kit::component::IndexPath::default().row(row)),
                window,
                cx,
            )
        });
        cx.notify();
    }

    /// The page was opened again: the grid of the mode in use goes on top.
    fn reopened(&mut self, cx: &mut Context<Self>) {
        self.grid_top = None;
        cx.notify();
    }

    /// `Core::appearance`, read again on `ViewChanged { Appearance }`.
    pub fn set_view(&mut self, view: AppearanceView, cx: &mut Context<Self>) {
        self.view = view;
        cx.notify();
    }
}

// ---- Privacy. ----

/// The web's `REMOTE_CONTENT_LABEL` (`shell/lounge/screens/settings/PrivacySection.tsx`).
pub const REMOTE_CONTENT_LABEL: &str = "Load pictures and previews from other sites";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyEvent {
    /// The switch: `Core::update_appearance` with `load_remote_content`. The owner shows it at once
    /// and puts it back if the save fails.
    SetLoadRemoteContent(bool),
    /// The settings failed to load and the user asked again: `Core::retry_failed`.
    Retry,
    /// A save of "off" was refused (`PrivacyView::held_off`) and the user asked again: save off.
    RetrySave,
    /// "Keep my voice out of replays": `Core::set_keep_voice_out_of_replays`.
    SetKeepVoiceOut(bool),
}

pub struct PrivacySettings {
    view: PrivacyView,
    /// `None` where this app has no voices in replays: the switch isn't shown.
    replay_voice: Option<ReplayVoiceSetting>,
}

impl EventEmitter<PrivacyEvent> for PrivacySettings {}

impl PrivacySettings {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self {
            view: PrivacyView::default(),
            replay_voice: None,
        }
    }

    /// `Core::privacy`, read again on `ViewChanged { Appearance }`.
    pub fn set_view(&mut self, view: PrivacyView, cx: &mut Context<Self>) {
        self.view = view;
        cx.notify();
    }

    /// `Core::replay_voice_setting`, read with the view.
    pub fn set_replay_voice(&mut self, setting: ReplayVoiceSetting, cx: &mut Context<Self>) {
        self.replay_voice = Some(setting);
        cx.notify();
    }
}

// ---- Sessions. ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionsEvent {
    /// A row's revoke button: `Core::revoke_session(session_id)`. Never sent for the current one.
    Revoke { session_id: String },
    /// "Sign out all other devices", once confirmed: `Core::revoke_other_sessions`.
    RevokeOthers,
    /// The list failed and the user asked again: `Core::retry_failed`.
    Retry,
    /// "Change in browser" under the sign-in methods, and the code dialog's "Continue in
    /// browser": the owner opens the web page.
    ChangeSignIn { url: String },
    /// "Sign in on your phone": the row and its dialog.
    Code(ShowCodeEvent),
}

pub struct SessionsSettings {
    view: SessionsView,
    sign_in: SignInMethodsView,
    clock: PanelClock,
    time: TimeFormat,
    notice: Option<(Severity, String)>,
    confirming: bool,
    code: show_code::ShowCodeUi,
    /// This server's encrypted chats, and what of the list follows it.
    e2ee: Option<(Entity<E2eeScreens>, Subscription)>,
    rows: e2ee_rows::Rows,
}

impl EventEmitter<SessionsEvent> for SessionsSettings {}

impl SessionsSettings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            code: show_code::ShowCodeUi::new(cx),
            view: SessionsView::default(),
            sign_in: SignInMethodsView::default(),
            clock: PanelClock::default(),
            time: TimeFormat::default(),
            notice: None,
            confirming: false,
            e2ee: None,
            rows: Default::default(),
        }
    }

    /// The server's encrypted chats: their state, notes and buttons on this page.
    pub fn set_e2ee(&mut self, screens: Entity<E2eeScreens>, cx: &mut Context<Self>) {
        if self.e2ee.as_ref().is_none_or(|(now, _)| *now != screens) {
            let observed = cx.observe(&screens, |_, _, cx| cx.notify());
            self.e2ee = Some((screens, observed));
            cx.notify();
        }
    }

    /// The page was gone to: a waiting device's row is brought into view again.
    pub fn reopened(&mut self, cx: &mut Context<Self>) {
        self.rows.forget();
        self.rows.scroll().set_offset(Point::default());
        cx.notify();
    }

    /// `Core::sessions`, read again on `ViewChanged { Sessions }`.
    pub fn set_view(&mut self, view: SessionsView, cx: &mut Context<Self>) {
        self.view = view;
        cx.notify();
    }

    /// `Core::sign_in_methods`, read again on `ViewChanged { Sessions }`.
    pub fn set_sign_in_methods(&mut self, view: SignInMethodsView, cx: &mut Context<Self>) {
        self.sign_in = view;
        cx.notify();
    }

    /// What "5 minutes ago" is measured from. The real clock unless a story fixes it.
    pub fn set_clock(&mut self, clock: PanelClock, cx: &mut Context<Self>) {
        self.clock = clock;
        cx.notify();
    }

    /// The zone "Signed in …" and "Expires …" are written in: the app's, unless a story fixes it.
    pub fn set_time(&mut self, time: TimeFormat, cx: &mut Context<Self>) {
        self.time = time;
        cx.notify();
    }

    /// A line over the list: "Signed out 3 other devices", or what failed.
    pub fn set_notice(&mut self, notice: Option<(Severity, String)>, cx: &mut Context<Self>) {
        self.notice = notice;
        cx.notify();
    }
}

// ---- Desktop app. ----

/// Who opens `semaphore://` links on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinkHandler {
    /// This app registered itself.
    Registered,
    /// The installed package (.deb, .rpm, the installer) owns the registration.
    PackageOwned,
    /// Another program is the default handler for the scheme.
    AnotherApp,
    NotRegistered,
    /// The user's handler list is managed by another tool (a symlinked `mimeapps.list`): this app
    /// won't change it.
    ManagedElsewhere,
    /// It couldn't be told.
    #[default]
    Unknown,
}

impl LinkHandler {
    /// The owner, for the settings row: "Opens semaphore:// links: …".
    pub fn owner(self) -> &'static str {
        match self {
            Self::Registered | Self::PackageOwned => "This app",
            Self::AnotherApp => "Another app",
            Self::NotRegistered => "Not registered",
            Self::ManagedElsewhere => "Managed outside the app",
            Self::Unknown => "Couldn't tell",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DesktopAppState {
    pub close_to_tray: bool,
    /// "Open semaphore:// links with this app": what the user chose, or, until they choose, what
    /// this build does (a packaged build registers on start; a development build doesn't).
    pub open_links: bool,
    pub links: LinkHandler,
    pub server_url: String,
    pub server_name: Option<String>,
    pub app_version: String,
    pub server_version: Option<String>,
    /// A line under the links button: what registering would do here.
    pub links_note: Option<String>,
    /// Why registering is turned off; the button shows disabled with this under it.
    pub links_blocked: Option<String>,
    /// W13: what the updater is doing.
    pub update: crate::update::UpdateStatus,
    /// Whether "Check for updates" does anything (a feed is configured and this install kind can
    /// update at all).
    pub update_enabled: bool,
    /// "Check for updates automatically", shown only where `update_enabled`.
    pub auto_update: bool,
    /// Why updates aren't offered, when they aren't.
    pub update_note: Option<String>,
    /// Whether the app has a log folder, which shows the log controls in About.
    pub log_folder: bool,
    /// Whether debug logging is on now (from the logs folder's `debug-until` file).
    pub debug_logging: bool,
    /// The outcome of the last "Export logs", shown under the button.
    pub logs_note: Option<(Severity, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopAppEvent {
    SetCloseToTray(bool),
    /// "Open semaphore:// links with this app": register on start, or take the registration away.
    SetOpenLinks(bool),
    /// "Add a server": the owner shows the connect step over the app.
    AddServer,
    /// "Name and address" of the server on screen.
    RenameServer,
    /// "Remove this server": the owner asks first.
    RemoveServer,
    /// W13: "Check for updates".
    CheckForUpdates,
    /// "Check for updates automatically".
    SetAutoUpdate(bool),
    /// "Open log folder": the owner opens the logs directory through its open seam.
    OpenLogFolder,
    /// "Debug logging": record at debug level for 24 hours, or stop at once.
    SetDebugLogging(bool),
    /// "Export logs": the owner asks where and writes the logs zip.
    ExportLogs,
}

pub struct DesktopAppSettings {
    state: DesktopAppState,
    /// The install command last copied, so its button says so.
    copied_command: Option<String>,
}

impl EventEmitter<DesktopAppEvent> for DesktopAppSettings {}

impl DesktopAppSettings {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self {
            state: DesktopAppState::default(),
            copied_command: None,
        }
    }

    pub fn set_state(&mut self, state: DesktopAppState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}
