//! The window's content: a splash while core starts, the sign-in screens while signed out, the shell
//! once signed in. It follows core's session, so a sign-out from anywhere, a refused session
//! included, comes back here.

use crate::AppConfig;
use crate::conversation::{ConversationPane, Hidden, PaneEvent};
use crate::files::{self, AppMedia, PreviewFetcher};
use crate::runtime::Activity;
use crate::services::{self, Services, StartOptions};
use crate::settings::{Account, SettingsStore, ShareSettings, ShareSize};
use crate::viewer::{PictureViewer, ViewerEvent};
use crate::voice::{AppVoice, VoiceRequest};
use account::ProfileFrom;
use gpui_kit::accesskit::Live;
use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{AttachmentKind, AttachmentView};
use semaphore_core::model::{
    ChannelKind, CommunityRow, ControlAction, ErrorView, LoadState, LocalShare, SessionState,
    ViewKey, VoiceRoom, VoiceStatus,
};
use semaphore_core::platform::{CaptureKind, PickerKind};
use semaphore_core::servers::{self, ServerId};
use semaphore_core::{ConnectionState, Core, CoreEvent};
use semaphore_platform_desktop::lifecycle::{self, OsEvent, OsWatcher};
use semaphore_ui::Shell;
use semaphore_ui::auth::{AuthEvent, AuthScreen, AuthStep};
use semaphore_ui::kit::{
    Button, Dialog, IconSize, Menu, MenuCloseReason, MenuItem, Spinner, Variant, text,
};
use semaphore_ui::messages::LruImageCache;
use semaphore_ui::nav::Route;
use semaphore_ui::settings::{SettingsTab, ptt_key_label};
use semaphore_ui::shell::lounge::InboxHome;
use semaphore_ui::shell::lounge::call::ReplayNoticeBar;
use semaphore_ui::shell::{ContentProps, CoreSource, RouteAsideProps, RouteAsideSlot, ShellEvent};
use semaphore_ui::theme::SemTheme as _;
use semaphore_ui::voice::{
    PickerModel, PickerSource, PickerState, PttAction, PttContext, PttInput, PttState,
    QualityLevel, ShareDialogActions, ShareDialogModel, ShareMode, ShareReplay,
    ShareResolutionChoice, UploadEstimate, VideoFrames, VoiceController, VoiceStage,
    VoiceStageModel, ptt_decide, share_dialog,
};
use server_root::ServerRoot;
use std::rc::Rc;
use std::sync::{Arc, PoisonError};

pub mod about;
pub mod account;
pub mod admin;
pub mod calls;
pub mod community;
pub mod crash_notice;
pub mod downloads;
mod e2ee;
mod entrance;
pub mod in_use;
pub mod inbox;
pub mod last_channel;
pub mod manage;
mod media;
pub mod moderation;
pub mod onboarding;
pub mod openh264;
pub mod prejoin;
pub mod quit;
mod recent_emoji;
pub mod rejoin;
pub mod replay;
mod sign_out;
#[cfg(test)]
pub(crate) use replay::save_clip;
#[cfg(test)]
pub(crate) use server::tests::{TestClock, TestSecrets};
pub mod roles;
pub mod server;
pub mod server_account;
mod server_calls;
mod server_inbox;
pub mod server_root;
mod several;
mod several_friends;
mod several_inbox;
pub mod spelling;
pub mod startup;
pub mod u9;
pub mod update;
pub(crate) mod zoom;

/// Resuming the session stored at the last run.
#[derive(Debug, Clone, PartialEq)]
enum Restore {
    /// Nothing to resume, or done.
    Idle,
    Running,
    /// The server didn't answer. The stored session is kept for another try.
    Unreachable {
        url: String,
        error: ErrorView,
    },
    /// The server is older than this app works with. The stored session is kept.
    TooOld {
        url: String,
        name: Option<String>,
    },
}

/// What the sign-in screen calls a server it hasn't asked the name of: its host.
fn server_label(url: &str) -> String {
    let host = url.split("://").nth(1).unwrap_or(url);
    host.split('/').next().unwrap_or(host).to_owned()
}

/// What the dialog's choices would send, from the encoder's own table: the selected source scaled
/// to fit the preset (or, before one is picked, the preset's box), with every simulcast layer's
/// ceiling added up. `None` for Source with no size to go by (Wayland, or nothing picked yet).
fn upload_estimate(model: &ShareDialogModel) -> Option<UploadEstimate> {
    use semaphore_media_livekit::publish::{ScreenSharePublish, bounds, fit_capture};
    let resolution = model.shown_resolution().to_core();
    let at_most = model.source_size().is_none();
    let (width, height) = match (model.source_size(), bounds(resolution)) {
        (Some((width, height)), _) => fit_capture(width, height, resolution),
        (None, Some(size)) => size,
        (None, None) => return None,
    };
    let publish = ScreenSharePublish::new(width, height, model.fps);
    let bits_per_second = publish.top.max_bitrate
        + publish
            .lower
            .iter()
            .map(|layer| layer.max_bitrate)
            .sum::<u64>();
    Some(UploadEstimate {
        bits_per_second,
        width,
        height,
        at_most,
    })
}

/// What a replay of the dialog's choices takes: the picture it would send (its top layer) and
/// the sound, as the Replay length setting and the capture dialog work it out.
fn share_replay(model: &ShareDialogModel, minutes: u32, limit_bytes: Option<u64>) -> ShareReplay {
    ShareReplay {
        minutes,
        bits_per_second: upload_estimate(model).map(|estimate| {
            crate::local_replays::share_bits(
                estimate.width,
                estimate.height,
                model.fps,
                model.audio,
            )
        }),
        limit_bytes,
    }
}

/// The dialog's choices as the settings file spells them.
fn share_settings_of(model: &ShareDialogModel) -> ShareSettings {
    ShareSettings {
        resolution: match model.resolution {
            ShareResolutionChoice::P480 => ShareSize::P480,
            ShareResolutionChoice::P720 => ShareSize::P720,
            ShareResolutionChoice::P1080 => ShareSize::P1080,
            ShareResolutionChoice::P1440 => ShareSize::P1440,
            ShareResolutionChoice::P2160 => ShareSize::P2160,
            ShareResolutionChoice::Source => ShareSize::Native,
        },
        fps: model.fps,
        audio: model.audio,
    }
}

/// The list's id for the server this run starts on, else a new one. `servers.json` first comes
/// to name what `last-server` does, so that the id used is the one saved.
fn server_id_of(data_dir: &std::path::Path, settings: &crate::settings::Settings) -> ServerId {
    servers::start(data_dir, |url| settings.name_for(url).map(str::to_owned));
    let last = servers::read_last_server(data_dir);
    let list = servers::ServerList::load(data_dir, last.as_deref());
    last.and_then(|url| list.entry(&url))
        // One being removed isn't started on: the next is, as `services::start` picks it.
        .and_then(|entry| match entry.removing {
            true => list.servers.iter().find(|entry| !entry.removing),
            false => Some(entry),
        })
        .map(|entry| entry.id.clone())
        .or_else(ServerId::random)
        .unwrap_or_else(semaphore_ui::kit::story_server)
}

/// One write to `servers.json` or `last-server`, waiting its turn.
type ListJob = Box<dyn FnOnce() + Send>;

pub struct AppRoot {
    config: Rc<AppConfig>,
    activity: Arc<Activity>,
    /// The one server: its core, services, files, pane and inbox (`server_root`).
    server_root: Entity<ServerRoot>,
    /// The other servers, and what is kept about all of them (`several`).
    several: several::Several,
    /// A sign-out that core has a say in (`sign_out.rs`), and how many there were.
    leaving: Option<sign_out::Leaving>,
    leaves: u64,
    /// The accounts signed out of in this run, which the server list no longer names.
    signed_out_of: std::collections::HashMap<ServerId, String>,
    /// What a test was asked to answer for core, once set.
    #[cfg(test)]
    core_asked: Option<Vec<semaphore_core::model::E2eeSignOut>>,
    #[cfg(test)]
    core_for_leaving: Option<std::sync::Arc<semaphore_core::Core>>,
    /// Set once a second server is open: links in messages then look for their server.
    opens_servers: Rc<std::cell::Cell<bool>>,
    /// Every server's files, for the picture resolver.
    medias: several::Medias,
    /// The one keep-awake every core holds its part of.
    awake: Option<Arc<several::Awake>>,
    /// The server the sign-in step is for, once one answered.
    server: Option<(String, String)>,
    /// Whose saved volumes core and the engine were given: put back at sign-out.
    volumes_of: Option<Account>,
    auth: Option<Entity<AuthScreen>>,
    shell: Option<Entity<Shell>>,
    /// The settings write waiting after a last-channel change (`last_channel.rs`).
    settings_save: Option<Task<()>>,
    saving: last_channel::Saving,
    /// What the notice about the settings says, until dismissed.
    settings_notice: Option<semaphore_ui::settings::SettingsNotice>,
    /// Refreshes a connected call's saved time every minute (`rejoin.rs`).
    call_refresh: Option<Task<()>>,
    /// The session the screens were last built for.
    shown: Option<SessionState>,
    /// Signed-in sessions go to their first community once, as the web's last route would.
    landed: bool,
    /// About Semaphore Chat, while it is open (the menu's item or the account menu).
    about: Option<Entity<semaphore_ui::about::AboutDialog>>,
    about_subscription: Option<Subscription>,
    /// The crash notice, when the last run crashed and left a report.
    crash_notice: crash_notice::CrashNotice,
    /// Changing server: the dialog in Settings and the sign-in screen's connect step (`server`).
    server_change: server::ServerChange,
    restore: Restore,
    /// The retry of a restore that found the server unreachable, and the password-store notice.
    startup: startup::Startup,
    /// The server the last-server file names, once written for this session.
    remembered: Option<String>,
    /// The `servers.json` jobs' queue, made with the first of them ([`Self::list_job`]).
    list_jobs: Option<async_channel::Sender<ListJob>>,
    os_watcher: Option<OsWatcher>,
    voice: Option<Arc<AppVoice>>,
    stage: Option<Entity<VoiceStage>>,
    /// The window's video frames, for the stage and the call surface.
    frames: Option<Arc<VideoFrames>>,
    /// The voice channel's name, from when it was joined.
    voice_channel_name: String,
    /// The narrow bar's "more" sheet.
    more_open: bool,
    /// The share dialog, while it's open.
    share: Option<ShareDialogModel>,
    /// The settings, as changed in this run; saved on each change.
    settings: SettingsStore,
    /// Inline audio and video players, when the app is built with them (`crate::player`).
    players: Option<semaphore_ui::player::Players>,
    /// The picture viewer while it is open; it owns the decodes it draws from.
    viewer: Option<Entity<PictureViewer>>,
    viewer_subscription: Option<Subscription>,
    /// Downloads running now: Cancel stops one, and signing out stops them all.
    downloads: downloads::Active,
    /// W2: DMs, friends, notifications, links and idle (`inbox`).
    inbox: inbox::Inbox,
    /// W3: profiles, settings, Home, creating a community (`account`).
    account: account::Account,
    /// W3: the signed-out pages (`onboarding`).
    onboarding: onboarding::Onboarding,
    /// W4: incoming calls, DM calls, the participant menu, soundboard, the call slot, debug panel.
    calls: calls::Calls,
    /// UI freeze hubs: WA, WM, WU, WP (each lane reads its own).
    #[allow(dead_code)]
    u9: u9::U9Area,
    #[allow(dead_code)]
    /// W13: the updater, the update card and the settings row (`update`).
    updates: update::Updates,
    /// Cisco's OpenH264: its background job and status (`openh264`).
    openh264: openh264::Openh264,
    /// The push-to-talk key is down, and the key that opened the microphone.
    ptt_held: bool,
    ptt_key_held: Option<String>,
    /// The mic was a hold button at the last draw: when it stops being one, the hold is released.
    mic_holds: bool,
    /// What a test says the engine's audio devices failed with.
    #[cfg(test)]
    test_audio_error: Option<String>,
    /// The question a quit is waiting on, while files are on their way (`quit`).
    quit_question: Option<quit::QuitThen>,
    /// The window's fallback focus: with no widget focused, window keys still reach the root.
    root_focus: FocusHandle,
    /// What the server said about itself when it was last probed.
    server_info: Option<semaphore_core::model::ServerInfo>,
    window: AnyWindowHandle,
    /// A voice room is in the view: the idle memory trim holds off while it's true.
    call_live: Arc<std::sync::atomic::AtomicBool>,
    _subscriptions: Vec<Subscription>,
}

impl AppRoot {
    pub fn new(config: AppConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Before the first draw, so a saved zoom never flashes at 100 %.
        window.set_ui_zoom(
            semaphore_ui::zoom::factor(config.settings.get().zoom_percent),
            cx,
        );
        let config = Rc::new(config);
        let activity = Arc::new(Activity::default());
        let call_live = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // Before any download of this run can start.
        files::clean_partial_downloads(&config.data_dir);
        let server_id = server_id_of(&config.data_dir, config.settings.get());
        let started = services::start(
            StartOptions {
                secrets: config.secrets.clone(),
                clock: config.clock.clone(),
                data_dir: config.data_dir.clone(),
                audio: config.audio.clone(),
                heartbeat: config.heartbeat,
                video_sources: config.video_sources.clone(),
                screen_capture: config.screen_capture.clone(),
                system_audio: config.system_audio.clone(),
                cache_dir: config.cache_dir.clone(),
            },
            activity.clone(),
        );
        several::pump_events(server_id.clone(), started.events, cx);
        let services = started.services;
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(services) = services.recv().await {
                this.update_in(cx, |this, window, cx| this.started(services, window, cx))
                    .ok();
            }
        })
        .detach();
        let window_handle = window.window_handle();
        let server_root = cx.new(|_| {
            ServerRoot::new(
                server_id.clone(),
                config.notifier.clone(),
                window_handle,
                config.time,
                config.clock.clone(),
            )
        });
        let asks = server_root::subscribe(&server_root, cx);
        crate::memory::trim_when_idle(activity.clone(), call_live.clone(), cx);
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            let active = window.is_window_active();
            if let Some(core) = this.core(cx) {
                core.set_focused(active);
            }
            if let Some(pane) = this.pane(cx) {
                pane.update(cx, |pane, cx| pane.set_focused(active, cx));
            }
            // As the web's window `blur`: a push-to-talk key held while the window loses focus is
            // released, so the microphone never stays open in the background.
            if !active {
                this.ptt_release(cx);
            }
        });
        // "Match system": the OS switching light and dark redraws the app in the other mode.
        let appearance = cx.observe_window_appearance(window, |this, _, cx| {
            this.refresh_appearance(cx);
        });
        let settings = config.settings.clone();
        let opens_servers: Rc<std::cell::Cell<bool>> = Rc::default();
        let browser = config
            .open_url
            .clone()
            .unwrap_or_else(|| Rc::new(|url: &str, cx: &mut App| cx.open_url(url)));
        let open_url = several::link_opener(cx.weak_entity(), opens_servers.clone(), browser);
        cx.set_global(crate::Seams {
            pick_files: config
                .pick_files
                .clone()
                .unwrap_or_else(crate::system_pick_files),
            save_path: config
                .save_path
                .clone()
                .unwrap_or_else(crate::system_save_path),
            open_url,
            open_path: config.open_path.clone().unwrap_or_else(|| {
                Rc::new(|path: &std::path::Path, cx: &mut App| cx.open_with_system(path))
            }),
        });
        // The app menu's actions act on this root, and its Close to Tray item starts checked.
        // Check for Updates starts disabled: the updater is started once the services are.
        crate::menu::target(cx);
        let mut updates = update::Updates::default();
        updates
            .synced
            .menu_changed(settings.get().close_to_tray, false);
        crate::menu::install(cx, settings.get().close_to_tray, false);
        // The theme this app last showed, until the server's appearance arrives.
        if let Some(choice) = settings
            .get()
            .theme
            .as_deref()
            .and_then(semaphore_ui::theme::ThemeInput::parse)
        {
            semaphore_ui::theme::apply(choice, cx);
        }
        // Settings > Language: the composer's spellcheck, parsed in the background.
        spelling::configure(settings.get(), cx);
        // Any key in the window is input, for idle.
        let keys = cx.observe_keystrokes(|this, _, _, cx| this.input_seen(cx));
        // The focused element went away (a closed viewer or dialog, a pane no longer shown): key
        // dispatch falls back to the window's root node, outside this view, and push to talk goes
        // deaf, or never hears the release of a key it holds. The focus comes back to the root.
        // Only when the element that left the drawn tree is the one still focused: focus also
        // moves to elements before they are first drawn (a thread's composer as its panel opens,
        // which can take frames), and those keep it.
        let root_focus = cx.focus_handle();
        let focus_out = cx.on_focus_out(&root_focus, window, |this, event, window, cx| {
            let Some(focused) = window.focused(cx) else {
                // Nothing focused at all: `render` gives the root the focus.
                return;
            };
            let gone = event.blurred == focused && !this.root_focus.contains_focused(window, cx);
            if gone {
                window.focus(&this.root_focus, cx);
            }
        });
        let crash_notice = crash_notice::CrashNotice::open(config.crash_report.clone(), window, cx);
        // A file this build leaves alone: said once, at the start of the run.
        let settings_notice = settings_notice_for(settings.read_only());
        Self {
            crash_notice,
            server_change: Default::default(),
            settings,
            more_open: false,
            share: None,
            config,
            activity,
            server_root,
            several: Default::default(),
            leaving: None,
            leaves: 0,
            signed_out_of: Default::default(),
            #[cfg(test)]
            core_asked: None,
            #[cfg(test)]
            core_for_leaving: None,
            opens_servers,
            medias: Default::default(),
            awake: None,
            server: None,
            volumes_of: None,
            auth: None,
            shell: None,
            settings_save: None,
            saving: Default::default(),
            settings_notice,
            call_refresh: None,
            shown: None,
            landed: false,
            about: None,
            about_subscription: None,
            restore: Restore::Idle,
            startup: Default::default(),
            remembered: None,
            list_jobs: None,
            os_watcher: None,
            voice: None,
            stage: None,
            frames: None,
            voice_channel_name: String::new(),
            players: None,
            viewer: None,
            viewer_subscription: None,
            downloads: downloads::Active::default(),
            inbox: inbox::Inbox::default(),
            account: account::Account::default(),
            onboarding: onboarding::Onboarding::default(),
            calls: calls::Calls::default(),
            call_live,
            u9: u9::U9Area::default(),
            updates,
            openh264: openh264::Openh264::default(),
            ptt_held: false,
            ptt_key_held: None,
            mic_holds: false,
            #[cfg(test)]
            test_audio_error: None,
            quit_question: None,
            root_focus,
            server_info: None,
            window: window.window_handle(),
            _subscriptions: vec![asks, activation, appearance, keys, focus_out],
        }
    }

    /// The largest file this server takes, once it has said.
    fn max_file_bytes(&self) -> Option<u64> {
        self.server_info
            .as_ref()
            .and_then(|info| info.max_file_bytes)
    }

    /// The signed-in account, for what is kept per person ([`crate::settings::Account`]).
    pub(super) fn people(&self, cx: &App) -> Option<Account> {
        Some(Account {
            scope: self.last_channel_scope(cx)?,
        })
    }

    /// At sign-in: what was saved before keys named an account becomes this account's, if this
    /// is its server (`Settings::move_bare_entries`).
    fn move_bare_entries(&mut self, cx: &mut Context<Self>) {
        if self.settings.get().bare_moved {
            return;
        }
        let url = self.services(cx).and_then(|s| s.backend.server_url());
        if let (Some(url), Some(account)) = (url, self.people(cx)) {
            self.update_settings(cx, |settings| settings.move_bare_entries(&account, &url));
        }
    }

    /// Core and the engine keep a volume until told another: at sign-out, everything the account
    /// that just left had set goes back to 100, or the next one would hear it.
    fn reset_volumes(&mut self, cx: &App) {
        let (Some(account), Some(core)) = (self.volumes_of.take(), self.core(cx)) else {
            return;
        };
        let settings = self.settings.get();
        for user_id in settings.user_volumes_of(&account).into_keys() {
            core.set_participant_volume(user_id, 100);
        }
        for user_id in settings.screen_share_volumes_of(&account).into_keys() {
            core.set_screen_share_volume(user_id, 100);
        }
    }

    /// Core's muted soundboard people become this account's, and no one else's.
    fn apply_soundboard_mutes(&self, core: &Core, cx: &App) {
        let muted = self
            .people(cx)
            .map(|account| self.settings.get().soundboard_muted_of(&account))
            .unwrap_or_default();
        for user_id in core.soundboard_muted() {
            if !muted.contains(&user_id) {
                core.set_soundboard_muted(user_id, false);
            }
        }
        for user_id in muted {
            core.set_soundboard_muted(user_id, true);
        }
    }

    // ---- The one server (`server_root`). ----

    /// What this run's files and notification tags name the server.
    pub fn server_id(&self, cx: &App) -> ServerId {
        self.server_root.read(cx).id.clone()
    }

    pub fn core(&self, cx: &App) -> Option<Arc<Core>> {
        self.server_root.read(cx).core()
    }

    pub(super) fn services(&self, cx: &App) -> Option<Rc<Services>> {
        self.server_root.read(cx).services.clone()
    }

    fn media(&self, cx: &App) -> Option<Rc<AppMedia>> {
        self.server_root.read(cx).media.clone()
    }

    /// Moves whenever an event or a command result arrives, for the headless rig.
    /// The inline players, when the app is built with them.
    pub fn players(&self) -> Option<&semaphore_ui::player::Players> {
        self.players.as_ref()
    }

    pub fn activity(&self) -> Arc<Activity> {
        self.activity.clone()
    }

    pub fn pane(&self, cx: &App) -> Option<Entity<ConversationPane>> {
        self.server_root.read(cx).pane.clone()
    }

    pub fn shell(&self) -> Option<&Entity<Shell>> {
        self.shell.as_ref()
    }

    /// The settings as changed in this run.
    pub fn settings(&self) -> &crate::settings::Settings {
        self.settings.get()
    }

    /// Changes the settings and saves them. A failed save keeps the change in memory, is retried,
    /// and is said on screen if it goes on failing.
    pub fn update_settings(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut crate::settings::Settings),
    ) {
        let result = self.settings.update(change);
        self.settings_written(result, false, cx);
    }

    /// The notice about the settings, with its Dismiss button.
    fn settings_notice_element(&self, root: WeakEntity<Self>) -> Option<AnyElement> {
        let notice = self.settings_notice?;
        Some(semaphore_ui::settings::settings_notice(
            notice,
            move |_, cx| {
                root.update(cx, |root, cx| root.show_settings_notice(None, cx))
                    .ok();
            },
        ))
    }

    /// The notice that someone in the call keeps its voices, while this app has replays of its
    /// own: an app without them is left out of everyone's.
    fn replay_notice_element(&self, root: WeakEntity<Self>, cx: &App) -> Option<AnyElement> {
        if !self.has_local_replays(cx) {
            return None;
        }
        let notices = self.call_core(cx)?.voice().replay_notices;
        if notices.is_empty() {
            return None;
        }
        let (settings, dismiss) = (root.clone(), root);
        Some(
            ReplayNoticeBar::new(
                notices,
                std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                    settings
                        .update(cx, |root, cx| {
                            // The switch is a setting of the server the call is on.
                            root.show_call_server(window, cx);
                            root.open_settings(SettingsTab::Privacy, cx);
                        })
                        .ok();
                }),
                std::rc::Rc::new(move |named, _, cx: &mut App| {
                    dismiss
                        .update(cx, |root, cx| {
                            if let Some(core) = root.call_core(cx) {
                                core.dismiss_replay_notices(named);
                            }
                        })
                        .ok();
                }),
            )
            .into_any_element(),
        )
    }

    /// What the frame says over every page.
    fn frame_notices(&self, root: WeakEntity<Self>, cx: &App) -> Option<AnyElement> {
        let settings = self.settings_notice_element(root.clone());
        let replay = self.replay_notice_element(root, cx);
        match (settings, replay) {
            (Some(one), Some(other)) => Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(semaphore_ui::kit::spacing(1.))
                    .child(one)
                    .child(other)
                    .into_any_element(),
            ),
            (one, other) => one.or(other),
        }
    }

    /// A `semaphore://` link the OS handed over, already parsed: routed now, or kept until
    /// sign-in.
    pub fn open_link(&mut self, link: semaphore_ui::nav::DeepLink, cx: &mut Context<Self>) {
        log::debug!("deep link received kind={}", link.kind());
        self.route_link(link, cx);
    }

    /// The user clicked the OS notification with this tag: it's marked read, and what it's about
    /// opens.
    pub fn open_notification(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.notification_clicked(tag, window, cx);
    }

    /// Ends core and the socket. The stored session stays.
    pub fn shutdown(&mut self, cx: &mut Context<Self>) {
        // A debounced settings save still waiting would be lost with the process.
        self.flush_pending_settings();
        self.stop_updates();
        self.abandon_add_for_quit(cx);
        self.shut_servers_down(cx);
    }

    /// What every server's core is told before anything runs on it, and its files' face.
    fn set_up_core(
        &mut self,
        services: &Services,
        server: ServerId,
        cx: &mut Context<Self>,
    ) -> Rc<AppMedia> {
        let core = services.core.clone();
        // The one third-party media switch (pictures from other sites): off until the server has
        // answered for this account (`refresh_appearance`), as the web's `useLoadRemoteContent`.
        core.set_third_party_media(false);
        // The soundboard's volume, as saved on this device. Muted people are per account: at sign-in.
        core.set_soundboard_volume(u32::from(self.settings.get().voice.soundboard_volume));
        core.set_entrance_sounds_on(self.settings.get().voice.entrance_sounds);
        // W4: the system stays awake during calls (`AppConfig::keep_awake`).
        if let Some(keep_awake) = self.config.keep_awake.clone() {
            let awake = self
                .awake
                .get_or_insert_with(|| several::Awake::new(keep_awake));
            core.set_keep_awake(awake.holder());
        }
        // Browser sign-in's listener on 127.0.0.1.
        core.set_loopback(Arc::new(
            semaphore_platform_desktop::loopback::DesktopLoopback,
        ));
        // Files: one store for the process, redrawn into whenever a fetch lands.
        let (arrived, landed) = async_channel::unbounded();
        cx.spawn(async move |_, cx| {
            while landed.recv().await.is_ok() {
                while landed.try_recv().is_ok() {}
                cx.update(|cx| cx.refresh_windows());
            }
        })
        .detach();
        let media = Rc::new(AppMedia {
            server,
            core,
            exec: services.exec.clone(),
            store: files::store(),
            previews: Arc::new(PreviewFetcher::with_destinations(
                // Off until the appearance settings land (`refresh_appearance`).
                false,
                if self.config.media_allow_private {
                    files::destinations::Destinations::AlsoPrivate
                } else {
                    files::destinations::Destinations::PublicOnly
                },
            )),
            arrived,
            community: std::cell::RefCell::new(None),
            upload_previews: Default::default(),
        });
        self.medias.borrow_mut().push(media.clone());
        media
    }

    /// A server's inline players, over the window's one set of frames.
    fn players_for(
        &self,
        services: &Services,
        server: ServerId,
        media: &Rc<AppMedia>,
    ) -> Option<semaphore_ui::player::Players> {
        let frames = self.frames.clone()?;
        let players = crate::player::players(server, services, self.activity.clone(), frames)?;
        players.set_posters(files::poster_resolver(media));
        // The voice settings' output, for the attachment and clip players too.
        players.set_output_device(self.settings.get().voice.output_device.clone());
        Some(players)
    }

    fn started(&mut self, mut services: Services, window: &mut Window, cx: &mut Context<Self>) {
        calls::target_debug_panel(cx);
        let others = std::mem::take(&mut services.others);
        let id = self.server_id(cx);
        self.hear(id.clone(), services.core.clone());
        // What an earlier run didn't finish removing.
        for entry in std::mem::take(&mut services.removed) {
            self.update_settings(cx, |settings| {
                settings.forget_server(&entry.url, entry.legacy)
            });
        }
        let quiet = servers::ServerList::load(&services.data_dir, services.last_server.as_deref())
            .servers
            .iter()
            .any(|entry| entry.id == id && !entry.notifications);
        self.server_root
            .update(cx, |server, _| server.set_quiet(quiet));
        let media = self.set_up_core(&services, id.clone(), cx);
        let medias = self.medias.clone();
        let small = LruImageCache::new(semaphore_ui::messages::SMALL_BUDGET_BYTES, cx);
        cx.set_global(semaphore_ui::kit::AvatarImages {
            server: id,
            resolve: Rc::new(move |server, file_id| {
                medias
                    .borrow()
                    .iter()
                    .find(|media| media.server == *server)
                    .and_then(|media| media.avatar_resource(file_id))
            }),
            cache: small,
        });
        let handle = media.clone();
        self.server_root
            .update(cx, |server, _| server.media = Some(handle));
        let last_server = services.last_server.clone();
        // Before anything can change the server: whose the bare volume and mute entries are.
        let settings = self.settings.get();
        if !settings.bare_moved && settings.bare_server.is_none() && last_server.is_some() {
            let url = last_server.clone();
            self.update_settings(cx, |settings| settings.bare_server = url);
        }
        // Voice: frames for this window, the controls, and the stage, made once.
        let frames = VideoFrames::for_window(window);
        services.frames.attach(frames.clone());
        self.frames = Some(frames.clone());
        self.players = self.players_for(&services, self.server_id(cx), &media);
        let (requests, asks) = async_channel::unbounded();
        let voice = Arc::new(AppVoice {
            core: services.core.clone().into(),
            engine: services.engine.clone(),
            exec: services.exec.clone(),
            screens: services.screens.clone(),
            requests,
            vad_applied: Default::default(),
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(ask) = asks.recv().await {
                let gone = this
                    .update_in(cx, |this, window, cx| {
                        this.voice_request(ask, window, cx);
                        this.refresh_stage(cx);
                        cx.notify();
                    })
                    .is_err();
                if gone {
                    return;
                }
            }
        })
        .detach();
        voice.apply_settings(&self.settings.get().voice);
        let controller: Arc<dyn VoiceController> = voice.clone();
        let model = VoiceStageModel::default();
        let prefs = crate::voice::call_view_prefs(self.settings.get().call_view.as_ref());
        self.stage = Some(cx.new(|cx| {
            let mut stage = VoiceStage::new(model, frames, controller, window, cx);
            stage.set_prefs(prefs, cx);
            stage
        }));
        self.voice = Some(voice);
        let audio = services.audio.clone();
        let services = Rc::new(services);
        self.server_root
            .update(cx, |server, _| server.services = Some(services));
        // The saved replay length, now that there are services to tell.
        self.apply_replay_settings(cx);
        in_use::keep_fresh(cx, |this: &Self, cx| {
            let signed_in = this
                .cores(cx)
                .iter()
                .any(|(_, core)| matches!(core.session(), SessionState::SignedIn { .. }));
            let services = this.services(cx).filter(|_| signed_in)?;
            Some(services.data_dir.clone())
        });
        self.start_updates(window, cx);
        self.watch_openh264_needed(cx);
        self.sync_openh264(cx);
        self.start_inbox(audio, cx);
        self.forward_os_events(window, cx);
        for other in others {
            self.add_server(other, window, cx);
        }
        // With one server too: a link from outside is for a saved server, also while another
        // is being added.
        if let Some(data_dir) = self.services(cx).map(|s| s.data_dir.clone()) {
            self.read_server_list(&data_dir, cx);
        }
        if self.config.watch_os {
            let exec = self.services(cx).map(|services| services.exec.clone());
            if let Some(exec) = exec {
                let heard = self.several.heard.clone();
                let forward = self.startup.os_events();
                let sink: lifecycle::OsEventSink = Arc::new(move |event| {
                    if let Some(forward) = &forward {
                        forward.try_send(event).ok();
                    }
                    let heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
                    for (_, core) in heard.iter() {
                        let core = core.clone();
                        exec.fire(async move { apply_os_event(&core, event) });
                    }
                });
                self.os_watcher = Some(lifecycle::watch(sink));
            }
        }
        if let Some(url) = last_server {
            self.server = Some((url.clone(), self.saved_server_label(&url)));
            self.restore_session(url, window, cx);
        }
        self.push_servers_view(cx);
        cx.notify();
    }

    /// What the stage and the bar draw: core's view of the call, with quality from its participants
    /// and the audio share from the app.
    fn stage_model(&self, cx: &App) -> VoiceStageModel {
        let Some(core) = self.call_core(cx) else {
            return VoiceStageModel::default();
        };
        let voice = core.voice();
        let quality = voice
            .participants
            .iter()
            .map(|p| (p.identity.clone(), QualityLevel::from_core(p.quality)))
            .collect();
        let local_quality = voice
            .participants
            .iter()
            .find(|p| p.is_self)
            .map_or(QualityLevel::Unknown, |p| {
                QualityLevel::from_core(p.quality)
            });
        let (channel_name, is_dm) = match &voice.room {
            Some(VoiceRoom::Dm { dm_group_id }) => (
                core.dm(dm_group_id.clone())
                    .map(|row| semaphore_ui::dms::names::dm_title(&row))
                    .unwrap_or_default(),
                true,
            ),
            _ => (self.voice_channel_name.clone(), false),
        };
        // For the whole call: a rejoin keeps push to talk's button, though the key waits.
        let in_call = voice.status != VoiceStatus::Disconnected;
        let ptt = (self.ptt_setting() && in_call).then(|| PttState {
            held: self.ptt_held,
            key_label: self
                .configured_ptt_key()
                .map(|key| ptt_key_label(&key))
                .unwrap_or_default(),
        });
        let connected = voice.status == VoiceStatus::Connected;
        let timed_out_until = self.timed_out_until_label(&core);
        let audio_error = self
            .voice
            .as_ref()
            .and_then(|voice| voice.engine.snapshot().audio_error);
        #[cfg(test)]
        let audio_error = self.test_audio_error.clone().or(audio_error);
        let mic_failed = mic_failed(audio_error.as_deref());
        VoiceStageModel {
            mic_failed,
            timed_out_until,
            reconnect_attempt: voice.reconnect_attempt,
            voice,
            channel_name,
            is_dm,
            quality,
            local_quality,
            ptt,
            always_show_overlays: false,
            watched: self.watched_streams(),
            // Only a connected call's numbers are current: rejoining shows none rather than old ones.
            stats: connected
                .then(|| core.voice_diagnostics().media)
                .flatten()
                .as_ref()
                .map(semaphore_ui::voice::CallStats::from_media),
        }
    }

    /// When my community timeout ends, in the app's time format, while one runs in this call's
    /// channel: what the mic, camera and share say when they can't be used.
    fn timed_out_until_label(&self, core: &semaphore_core::Core) -> Option<String> {
        let until = core.voice_timed_out_until_ms()?;
        Some(semaphore_ui::voice::prejoin::until_label(
            &self.config.time,
            until,
        ))
    }

    /// Push to talk is on in settings and this call supports it: the mode the key and the bar's
    /// hold button belong to.
    fn ptt_mode(&self, cx: &App) -> bool {
        self.ptt_setting() && self.ptt_call(cx).0
    }

    fn ptt_setting(&self) -> bool {
        self.settings.get().voice.input_mode == crate::settings::InputMode::PushToTalk
    }

    /// What the rule needs from the call, from one read of core's voice view: connected, and
    /// allowed to speak (server mute and a missing SPEAK both outrank the key, as on the web).
    fn ptt_call(&self, cx: &App) -> (bool, bool) {
        self.call_core(cx).map_or((false, false), |core| {
            let voice = core.voice();
            (
                voice.status == VoiceStatus::Connected,
                !voice.server_muted && voice.local.may_speak,
            )
        })
    }

    fn configured_ptt_key(&self) -> Option<String> {
        self.settings.get().voice.push_to_talk_key.clone()
    }

    /// One key event or focus loss through the web's rule, then its effect.
    fn ptt_event(
        &mut self,
        input: PttInput<'_>,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> PttAction {
        let key = self.configured_ptt_key();
        let (connected, can_speak) = self.ptt_call(cx);
        let context = PttContext {
            key: key.as_deref(),
            connected,
            push_to_talk: self.ptt_setting(),
            can_speak,
            editable,
            held: self.ptt_held,
        };
        let action = ptt_decide(input, context);
        match action {
            PttAction::Start => {
                let started = match input {
                    PttInput::Down { key, .. } => Some(key.to_owned()),
                    _ => None,
                };
                self.ptt_held = true;
                self.ptt_key_held = started;
                if let Some(voice) = &self.voice {
                    voice.ptt_pressed(true);
                }
                self.refresh_stage(cx);
            }
            PttAction::Stop => self.ptt_release(cx),
            PttAction::Nothing => {}
        }
        action
    }

    /// Closes the microphone without redrawing: `refresh_stage` calls this while it already knows
    /// the model that follows.
    fn ptt_release_state(&mut self) {
        if !self.ptt_held {
            return;
        }
        self.ptt_held = false;
        self.ptt_key_held = None;
        if let Some(voice) = &self.voice {
            voice.ptt_pressed(false);
        }
    }

    fn ptt_release(&mut self, cx: &mut Context<Self>) {
        if !self.ptt_held {
            return;
        }
        self.ptt_release_state();
        self.refresh_stage(cx);
    }

    /// The key goes to a text field (one that is focused and drawn: a focused composer in a pane
    /// no longer shown doesn't count), or to the settings' key capture, which is listening for a
    /// new key. Either way a press types or is recorded; it doesn't transmit.
    fn ptt_typing_target(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let capturing = self
            .voice_tab(cx)
            .is_some_and(|tab| tab.read(cx).capturing());
        capturing || (self.root_focus.contains_focused(window, cx) && window.has_focused_input(cx))
    }

    /// Ours: the focused element must not see it at all. GPUI's clickables turn a Space or Enter
    /// key-up into a click unless the default is prevented, and a focused list or slider could
    /// stop a key-up before it bubbled back here.
    fn ptt_swallow(window: &mut Window, cx: &mut Context<Self>) {
        window.prevent_default();
        cx.stop_propagation();
    }

    /// Capture phase on the root: this runs before the focused element sees the key.
    fn ptt_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.to_lowercase();
        // The held key's auto-repeat (or a press whose release was lost) is still the held key.
        if self.ptt_held && self.ptt_key_held.as_deref() == Some(key.as_str()) {
            Self::ptt_swallow(window, cx);
            return;
        }
        if !self.ptt_setting() {
            return;
        }
        let editable = self.ptt_typing_target(window, cx);
        let input = PttInput::Down {
            key: &key,
            repeat: event.is_held,
        };
        if self.ptt_event(input, editable, cx) == PttAction::Start {
            // The web's `preventDefault`: the key must not also type, click, or trigger a menu item.
            Self::ptt_swallow(window, cx);
        }
    }

    /// Capture phase too: nothing below can swallow the release of the key that holds the mic.
    fn ptt_key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ptt_held {
            return;
        }
        let key = event.keystroke.key.to_lowercase();
        if self.ptt_event(PttInput::Up { key: &key }, false, cx) == PttAction::Stop {
            Self::ptt_swallow(window, cx);
        }
    }

    fn refresh_stage(&mut self, cx: &mut Context<Self>) {
        // The key changed in settings, the mode went back to voice activity, or the call ended:
        // the web's listener is unbound then and its cleanup closes the microphone.
        if self.ptt_held && (self.ptt_key_held != self.configured_ptt_key() || !self.ptt_mode(cx)) {
            self.ptt_release_state();
        }
        if let (Some(voice), Some(core)) = (&self.voice, self.call_core(cx)) {
            voice.core.set(core);
        }
        let mut model = self.stage_model(cx);
        // A hold ends with the button: the device gone, a rejoin, a deafen. The call view's mouse
        // hold is not known here, so the engine is told whoever held.
        let holds = model.voice.status == VoiceStatus::Connected
            && model
                .controls()
                .is_some_and(|controls| controls.mic.action == ControlAction::Hold);
        if std::mem::replace(&mut self.mic_holds, holds) && !holds {
            if let Some(voice) = &self.voice {
                voice.ptt_pressed(false);
            }
            self.ptt_held = false;
            self.ptt_key_held = None;
            if let Some(ptt) = &mut model.ptt {
                ptt.held = false;
            }
        }
        // The picker is for this call's share: a call that ended takes it away.
        if model.voice.room.is_none() {
            self.share = None;
            self.more_open = false;
            self.call_ended(cx);
        } else {
            self.call_in_room();
        }
        self.apply_server_mute(model.voice.server_muted);
        self.keep_call_timeout(cx);
        self.keep_stats_polled(calls::polls_stats(&model.voice), cx);
        // The call sending the camera ends the test: the engine let go of the camera when it
        // opened its own, and the tab says why it can't start another.
        let camera_published = matches!(
            model.voice.local.camera,
            LocalShare::On | LocalShare::Starting
        );
        if camera_published {
            self.stop_camera_test(cx);
        }
        if let Some(tab) = self.voice_tab(cx) {
            tab.update(cx, |tab, cx| tab.set_camera_published(camera_published, cx));
        }
        self.refresh_participant_menu(cx);
        // The channel list's watch buttons show what is watched.
        if let Some(shell) = &self.shell {
            // The watched streams are the call's: another server's lists don't show them.
            let watched = if self.has_several() && self.call_server(cx) != self.server_id(cx) {
                Default::default()
            } else {
                self.watched_streams()
            };
            shell.update(cx, |shell, cx| shell.set_watched(watched, cx));
        }
        let soundboard = self.soundboard_bar(cx);
        if let Some(stage) = &self.stage {
            stage.update(cx, |stage, cx| {
                stage.set_model(model, cx);
                stage.set_soundboard(soundboard, cx);
            });
        }
        cx.notify();
    }

    /// Joins a voice channel and shows it.
    pub fn join_voice(&mut self, channel_id: String, cx: &mut Context<Self>) {
        let (Some(services), Some(shell)) = (self.services(cx), self.shell.clone()) else {
            return;
        };
        let community = shell
            .read(cx)
            .nav()
            .current()
            .community_id()
            .map(str::to_owned);
        if let Some(community) = &community
            && let Some(channel) = services
                .core
                .channels(community.clone())
                .into_iter()
                .find(|channel| channel.id == channel_id)
        {
            self.voice_channel_name = channel.name;
        }
        self.prepare_join(cx);
        let Some(services) = self.services(cx) else {
            return;
        };
        let core = services.core.clone();
        let joining = channel_id.clone();
        let held = self.held_mute(&core, cx);
        services.exec.fire(async move {
            if let Some((muted, deafened)) = held {
                crate::voice::take_over_mute(&core, muted, deafened).await;
            }
            if let Err(error) = core.join_voice(joining).await {
                log::warn!("joining voice: {error}");
            }
        });
        if let Some(community_id) = community {
            shell.update(cx, |shell, cx| {
                shell.navigate(
                    Route::Channel {
                        community_id,
                        channel_id,
                    },
                    cx,
                )
            });
        }
        cx.notify();
    }

    /// An attachment clicked in the list: pictures open in the viewer, at the pressed one among
    /// its message's pictures; anything else goes to Save as.
    fn open_attachment(
        &mut self,
        attachments: Vec<AttachmentView>,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pressed) = attachments.get(index).cloned() else {
            return;
        };
        if pressed.kind != AttachmentKind::Image {
            self.save_attachment(pressed, cx);
            return;
        }
        let Some(media) = self.media(cx) else {
            return;
        };
        // One viewer at a time: a second open lets go of the first's pictures.
        self.close_viewer(Some(window), cx);
        let viewer = cx.new(|cx| PictureViewer::new(attachments, index, media, cx));
        self.viewer_subscription = Some(cx.subscribe_in(&viewer, window, Self::on_viewer_event));
        self.viewer = Some(viewer);
        cx.notify();
    }

    fn on_viewer_event(
        &mut self,
        _: &Entity<PictureViewer>,
        event: &ViewerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ViewerEvent::Close => self.close_viewer(Some(window), cx),
            ViewerEvent::Download(picture) => self.save_attachment(picture.clone(), cx),
        }
    }

    /// Closes the viewer; the kit's modal gives focus back to what opened it.
    fn close_viewer(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some(viewer) = self.viewer.take() {
            viewer.update(cx, |viewer, cx| viewer.release(window, cx));
        }
        self.viewer_subscription = None;
        cx.notify();
    }

    /// Fetches the file into a folder under the app's own data directory (private to this user,
    /// unlike the shared temp directory, where another local user could plant the path), marks it
    /// as downloaded from the internet (Windows' Mark-of-the-Web, so SmartScreen and the OS's
    /// warnings still apply) and hands its path to the OS's default app: an attachment the inline
    /// player can't play. Only audio and video go to the OS; anything else is saved instead.
    fn open_externally(&mut self, attachment: AttachmentView, cx: &mut Context<Self>) {
        // The name judged is the one written, which is what the OS sees.
        let name = files::open_externally_name(&attachment.file_id, &attachment.filename);
        if !files::may_open_with_the_os(&name) {
            log::info!(
                "saving {:?} instead of opening it: only audio and video go to the OS",
                files::safe_file_name(&attachment.filename)
            );
            self.save_attachment(attachment, cx);
            return;
        }
        let Some(services) = self.services(cx) else {
            return;
        };
        let directory = files::open_directory(&services.data_dir, &self.server_id(cx));
        let mut download = downloads::Download::new(&attachment.filename, &attachment.file_id);
        download.open = true;
        let target = downloads::Target::ToOpen(directory.join(name));
        self.save_bytes(download, target, cx);
    }

    /// Asks where, then fetches the file and writes it there, off the UI thread.
    fn save_attachment(&mut self, attachment: AttachmentView, cx: &mut Context<Self>) {
        if self.services(cx).is_none() {
            return;
        }
        self.download(
            downloads::Download::new(&attachment.filename, &attachment.file_id),
            cx,
        );
    }

    pub fn viewer_open(&self) -> bool {
        self.viewer.is_some()
    }

    /// The open picture viewer's index (0-based) and count, for the rig.
    pub fn viewer_position(&self, cx: &App) -> Option<(usize, usize)> {
        self.viewer
            .as_ref()
            .map(|viewer| viewer.read(cx).position())
    }

    /// The stage, for the rig's checks.
    pub fn stage(&self) -> Option<&Entity<VoiceStage>> {
        self.stage.as_ref()
    }

    pub fn app_voice(&self) -> Option<&Arc<AppVoice>> {
        self.voice.as_ref()
    }

    /// What the OS said, as the watcher would hand it over. The rig calls this directly.
    pub fn os_event(&self, event: OsEvent, cx: &App) {
        self.retry_on_os_event(event);
        self.every_core_hears(event, cx);
    }

    /// Remembers the server of a session that's signed in, for the next start to resume.
    fn remember_server(&mut self, cx: &mut Context<Self>) {
        let Some(services) = self.services(cx) else {
            return;
        };
        let Some(url) = services.backend.server_url() else {
            return;
        };
        self.remember_server_name(&url, cx);
        if self.remembered.as_ref() == Some(&url) {
            self.record_server(None, cx);
            return;
        }
        self.remembered = Some(url.clone());
        self.server = Some((
            url.clone(),
            self.server
                .as_ref()
                .filter(|(known, _)| *known == url)
                .map_or_else(|| server_label(&url), |(_, name)| name.clone()),
        ));
        self.record_server(Some(url), cx);
    }

    /// Off the main thread: what core's session says of the server in use goes into
    /// `servers.json`, and then `last_server`, if given, into its file.
    fn record_server(&mut self, last_server: Option<String>, cx: &App) {
        let Some(services) = self.services(cx) else {
            return;
        };
        let saved = self.settings.get().server_name.clone();
        // With several the list keeps what each was named; the server's own name doesn't replace it.
        let listed = self.listed_name(cx);
        let (core, backend) = (services.core.clone(), services.backend.clone());
        let data_dir = services.data_dir.clone();
        let id = self.server_id(cx);
        // A server still being added is saved by its own sign-in (`commit_added`), and one being
        // removed is left as it is marked.
        if self.pending_add() == Some(&id) || self.several.removing.as_ref() == Some(&id) {
            return;
        }
        self.list_job(
            move || {
                // The address is read here, with the session: a job that waited sees both as they are.
                if let Some(url) = backend.server_url() {
                    let name = saved
                        .as_ref()
                        .filter(|saved| saved.url == url)
                        .map(|saved| saved.name.as_str())
                        .or(listed.as_deref());
                    servers::record_session_as(&data_dir, &id, &core, &url, name);
                }
                if let Some(last_server) = last_server {
                    services::write_last_server(&data_dir, &last_server);
                }
            },
            cx,
        );
    }

    /// Runs a `servers.json` job off the main thread: one at a time, in the order asked for.
    fn list_job(&mut self, job: impl FnOnce() + Send + 'static, cx: &App) {
        let Some(services) = self.services(cx) else {
            return;
        };
        let jobs = self.list_jobs.get_or_insert_with(|| {
            let (sender, jobs) = async_channel::unbounded::<ListJob>();
            services.exec.handle().spawn(async move {
                while let Ok(job) = jobs.recv().await {
                    if let Err(error) = tokio::task::spawn_blocking(job).await {
                        log::warn!("saving the server list: {error}");
                    }
                }
            });
            sender
        });
        jobs.try_send(Box::new(job)).ok();
    }

    fn on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        self.settle_quit_question(cx);
        match event {
            CoreEvent::ViewChanged {
                view: ViewKey::Session,
            } => cx.notify(),
            CoreEvent::ViewChanged {
                view: ViewKey::Communities,
            } => self.land(cx),
            // Here and not in `ServerRoot`: sounds start in the order core's events arrive.
            CoreEvent::Notify { notification } => {
                if let Some(sound) = notification.sound
                    && !self.server_root.read(cx).quiet
                {
                    self.play(sound);
                }
            }
            CoreEvent::NotificationSound { sound } if !self.server_root.read(cx).quiet => {
                self.play(*sound)
            }
            CoreEvent::ViewChanged {
                view: ViewKey::Voice,
            } => {
                self.remember_call(cx);
                self.refresh_stage(cx);
            }
            // A rejoin waits for its community's channels (`reconcile`).
            CoreEvent::ViewChanged {
                view: ViewKey::Channels { .. },
            } if self.server_root.read(cx).call_memory.waiting() => cx.notify(),
            // Back online: pictures that failed for want of it are asked for as they're drawn.
            CoreEvent::ConnectionChanged {
                state: ConnectionState::Connected,
            } => {
                files::store().retry_failed();
                cx.notify();
            }
            _ => {}
        }
        self.account_on_core(event, cx);
        self.onboarding_on_core(event, cx);
        self.calls_on_core(event, cx);
        self.server_root
            .update(cx, |server, cx| server.manage_on_core(event, cx));
        self.media_on_core(event, cx);
        self.u9_on_core(event, cx);
        self.prejoin_on_core(event, cx);
    }

    /// After sign-in, the first community instead of an empty home.
    fn land(&mut self, cx: &mut Context<Self>) {
        if self.landed {
            return;
        }
        let (Some(core), Some(shell)) = (self.core(cx), self.shell.clone()) else {
            return;
        };
        if core.load_state(ViewKey::Communities) != LoadState::Ready {
            return;
        }
        let first: Option<CommunityRow> = core.communities().into_iter().next();
        self.landed = true;
        if let Some(first) = first
            && *shell.read(cx).nav().current() == Route::Home
        {
            shell.update(cx, |shell, cx| {
                shell.navigate(
                    Route::Community {
                        community_id: first.id,
                    },
                    cx,
                )
            });
        }
    }

    /// Builds or updates the screens for the session core has now.
    fn reconcile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core(cx) else {
            return;
        };
        // The splash, or the retry screen, until a restore has its answer.
        if self.restore != Restore::Idle {
            return;
        }
        let session = core.session();
        if matches!(session, SessionState::SignedIn { .. }) {
            // A store that was slow to answer is read again at each draw until it has.
            self.show_password_store(&session, cx);
        }
        // Once this session's screens are up; again at each draw while its lists load.
        if matches!(session, SessionState::SignedIn { .. }) && self.shell.is_some() {
            self.rejoin_call(window, cx);
        }
        if self.shown.as_ref() == Some(&session) {
            return;
        }
        self.shown = Some(session.clone());
        match &session {
            SessionState::SignedIn { .. } => {
                self.auth = None;
                // "Change server" was overtaken by the sign-in: not for a later sign-out.
                self.startup.open_connect = false;
                self.drop_onboarding_pages();
                self.drop_connect_test();
                self.commit_added(cx);
                self.remember_server(cx);
                self.note_signed_in(cx);
                self.move_bare_entries(cx);
                self.volumes_of = self.people(cx);
                if self.shell.is_none() {
                    self.apply_soundboard_mutes(&core, cx);
                    self.build_pane(window, cx);
                    self.shell = Some(self.build_shell(core.clone(), window, cx));
                    self.build_account(window, cx);
                    self.refresh_server_menu(cx);
                    // A link that came before sign-in is where this session lands.
                    self.landed = self.route_pending_link(cx);
                    self.land(cx);
                }
            }
            SessionState::SignedOut
            | SessionState::SignInFailed { .. }
            | SessionState::SigningIn => {
                if matches!(session, SessionState::SignedOut) {
                    self.record_server(None, cx);
                }
                let only = self.has_several().then(|| self.server_id(cx));
                self.cancel_downloads(only.as_ref(), cx);
                // Nothing of the last session's files stays in memory, or keeps playing.
                if matches!(session, SessionState::SignedOut) {
                    self.server_root
                        .update(cx, |server, _| server.clear_files());
                    // The next server's files may have the same paths (`server_id`).
                    if let Some(images) = cx.try_global::<semaphore_ui::kit::AvatarImages>() {
                        let cache = images.cache.clone();
                        cache.update(cx, |cache, cx| cache.release(Some(window), cx));
                    }
                    self.reset_volumes(cx);
                    // A call isn't rejoined after signing out.
                    self.forget_call(cx);
                    // Nor is what this account last shared offered to the next one.
                    if let Some(services) = self.services(cx) {
                        services.screens.forget_pick();
                    }
                }
                if let Some(players) = &self.players {
                    players.stop_all(cx);
                }
                self.close_viewer(Some(window), cx);
                self.shell = None;
                self.server_root
                    .update(cx, |server, cx| server.end_session(cx));
                self.drop_account();
                // Spelling accepts no account's own words until the next one's are read.
                spelling::forget_personal_words(cx);
                // Pictures from other sites wait for the next account's own answer: nothing of
                // this one's switch carries over.
                self.media_apply_third_party(false, cx);
                // Another server's call and ring go on.
                if !self.call_or_ring_elsewhere(cx) {
                    self.drop_calls();
                }
                // This session's notices go with it: none waits on the sign-in screen.
                let toasts = self.toasts();
                for id in [
                    replay::REPLAY_TOAST,
                    server_account::INVITE_NOTICE,
                    community::LINK_TOAST,
                ] {
                    toasts.dismiss(id, cx);
                }
                // Why the last session ended, in core's words for it: no notice for a sign-out
                // the person asked for.
                let notice = if matches!(session, SessionState::SignedOut) {
                    core.last_sign_out()
                        .and_then(semaphore_core::auth_forms::sign_out_notice)
                        .map(str::to_owned)
                } else {
                    None
                };
                let auth = match &self.auth {
                    Some(auth) => auth.clone(),
                    None => self.build_auth(window, cx),
                };
                if notice.is_some()
                    && let Some((url, name)) = self.server.clone()
                {
                    let step = self.sign_in_step(url, name, notice, cx);
                    auth.update(cx, |auth, cx| auth.set_step(step, cx));
                }
                auth.update(cx, |auth, cx| auth.set_session(session.clone(), cx));
                self.auth = Some(auth.clone());
                if std::mem::take(&mut self.startup.open_connect) {
                    self.open_connect_step(&auth, window, cx);
                }
                self.show_password_store(&session, cx);
                self.probe_for_sign_in(window, cx);
            }
        }
    }

    fn build_auth(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<AuthScreen> {
        let step = match self.server.clone() {
            Some((url, name)) => self.sign_in_step(url, name, None, cx),
            None => AuthStep::ServerUrl {
                testing: false,
                error: None,
            },
        };
        let prefill = self.config.server_url.clone();
        let imported = self
            .config
            .imported_server
            .clone()
            .filter(|_| prefill.is_none() && self.server.is_none());
        let auth = cx.new(|cx| {
            let mut auth = AuthScreen::new(step, window, cx);
            if let Some(url) = &prefill {
                auth.set_server_url(url, window, cx);
            }
            if let Some(server) = imported {
                auth.set_server_url(&server.url, window, cx);
                if let Some(name) = &server.name {
                    auth.set_server_name(name, window, cx);
                }
            }
            auth
        });
        self._subscriptions
            .push(cx.subscribe_in(&auth, window, Self::on_auth_event));
        auth
    }

    fn on_auth_event(
        &mut self,
        auth: &Entity<AuthScreen>,
        event: &AuthEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.auth.as_ref() != Some(auth) {
            return;
        }
        let Some(services) = self.services(cx) else {
            return;
        };
        let (core, exec) = (services.core.clone(), services.exec.clone());
        match event.clone() {
            // UI freeze: WU's hub file.
            AuthEvent::OpenInBrowser { url } => self.u9_open_in_browser(url, cx),
            AuthEvent::ConnectServer { url, name } => {
                self.connect_server(auth, url, name, window, cx)
            }
            AuthEvent::SignIn {
                server_url,
                username,
                password,
                number,
            } => {
                let auth = auth.downgrade();
                exec.run(
                    window,
                    cx,
                    async move { core.sign_in(server_url, username, password).await },
                    move |_, result, _, cx| startup::sign_in_ended(&auth, number, &result, cx),
                );
            }
            AuthEvent::ChangeServer => {
                if self.pending_add() == Some(&self.server_id(cx)) {
                    // Of a server being added: back to its address.
                    let url = self.server.as_ref().map(|(url, _)| url.clone());
                    self.cancel_add_server(window, cx);
                    self.open_add_server(url, None, window, cx);
                } else {
                    self.open_connect_step(auth, window, cx);
                }
            }
            AuthEvent::CancelChangeServer => self.cancel_connect_step(auth, cx),
            AuthEvent::Register => self.open_register(None, window, cx),
            AuthEvent::ForgotPassword => self.open_forgot_password(window, cx),
            AuthEvent::BrowserSignIn { .. } => self.start_browser_sign_in(window, cx),
            AuthEvent::CancelBrowserSignIn => {
                core.cancel_browser_sign_in();
                self.refresh_sign_in_step(cx);
            }
        }
    }

    /// The conversation pane for this session. Built per session: nothing of the last one (its
    /// conversation, rows, drafts, threads, unread marker) may reach the next, and a conversation
    /// shown again must be opened in core again, since signing out forgot it there.
    fn build_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let services = self.services(cx).expect("the pane is built once core is");
        let media = self.media(cx).expect("media is set up with core");
        let opener = cx.entity().downgrade();
        let open_attachment: crate::conversation::OpenAttachment =
            Rc::new(move |attachments, index, how, window, cx| {
                opener
                    .update(cx, |root, cx| match how {
                        crate::conversation::OpenHow::View => {
                            root.open_attachment(attachments, index, window, cx)
                        }
                        crate::conversation::OpenHow::Externally => {
                            if let Some(attachment) = attachments.into_iter().nth(index) {
                                root.open_externally(attachment, cx)
                            }
                        }
                    })
                    .ok();
            });
        let backend = services.backend.clone();
        let server_url: crate::conversation::ServerUrl = Rc::new(move || backend.server_url());
        let (core, exec) = (services.core.clone(), services.exec.clone());
        let (time, scrollbar) = (self.config.time, self.config.scrollbar);
        let clock = self.config.clock.clone();
        let (players, recent) = (self.players.clone(), self.recent_emoji(cx));
        let pane = cx.new(|cx| {
            ConversationPane::new(
                core,
                exec,
                time,
                scrollbar,
                media,
                players,
                open_attachment,
                server_url,
                window,
                cx,
            )
            .with_clock(clock)
            .with_recent_emoji(recent)
        });
        let subscription = cx.subscribe_in(&pane, window, Self::on_pane_event);
        self.server_root.update(cx, |server, _| {
            server.pane = Some(pane);
            server.pane_subscription = Some(subscription);
        });
    }

    fn build_shell(
        &mut self,
        core: Arc<Core>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Shell> {
        let pane = self.pane(cx).expect("the pane exists once core does");
        let stage = self.stage.clone().expect("the stage exists once core does");
        let root = cx.entity().downgrade();
        let content_core = core.clone();
        // Whether the middle column shows the call's stage, as the shell last drew it. It draws
        // the column before the bar, and the bar can't read the shell while the shell is drawing.
        let showing: Rc<std::cell::Cell<bool>> = Rc::default();
        let shown = showing.clone();
        let card_showing = showing.clone();
        let content = Rc::new(
            move |props: &ContentProps, window: &mut Window, cx: &mut App| {
                // A phone showing the left pane, or the shell's community home: no conversation is
                // on screen, so none is marked read or counted as seen (B12).
                if !props.shown {
                    let to = hidden_as(&props.route, props.centre_drawn);
                    pane.update(cx, |pane, cx| pane.hide(to, cx));
                    shown.set(false);
                    return div().into_any_element();
                }
                let (element, stage_shown) =
                    content(&pane, &stage, &content_core, &root, props, window, cx);
                shown.set(stage_shown);
                element
            },
        );
        let connection = core.connection();
        // Leave community: core's call on the net runtime, its refusal back to the question.
        let leave = self.services(cx).map(|services| {
            let (exec, leave_core) = (services.exec.clone(), core.clone());
            let slot: semaphore_ui::shell::LeaveCommunitySlot =
                Rc::new(move |community_id, _, cx| {
                    let core = leave_core.clone();
                    exec.task(cx, async move {
                        core.leave_community(community_id)
                            .await
                            .map_err(|error| error.line())
                    })
                });
            slot
        });
        let route_sidebar = self.build_inbox(window, cx);
        // B14: a conversation's own right island (the other person, or the group's members).
        let aside_root = cx.entity().downgrade();
        let route_aside: RouteAsideSlot = Rc::new(move |props: &RouteAsideProps, _, cx| {
            let root = aside_root.upgrade()?;
            root.read(cx).dm_aside(&props.route, cx)
        });
        let root_update_banner = self.update_banner_slot();
        let notice_root = cx.entity().downgrade();
        let settings_notice: semaphore_ui::shell::UpdateBannerSlot =
            std::rc::Rc::new(move |_, cx: &mut App| {
                let root = notice_root.upgrade()?;
                root.read(cx).frame_notices(notice_root.clone(), cx)
            });
        let last_channels = self.last_channels(cx);
        let bar_root = cx.entity().downgrade();
        let card_root = cx.entity().downgrade();
        let instance_label = self
            .server
            .as_ref()
            .map(|(url, _)| server_label(url))
            .unwrap_or_default();
        let server_id = self.server_id(cx);
        let shell = cx.new(|cx| {
            // The frame's call slot (B11): the call bar, with the call surface above it, wherever
            // the user is but the call's own view; the voice notice after a call.
            let bar: semaphore_ui::shell::VoiceBarSlot = Rc::new(move |window, cx| {
                let root = bar_root.upgrade()?;
                // The stage has a bar of its own.
                let stage_shown = showing.get();
                root.update(cx, |root, cx| root.call_slot(stage_shown, window, cx))
            });
            // The floating call card, over the frame, while watching a stream away from the stage.
            let card: semaphore_ui::shell::CallCardSlot = Rc::new(move |window, cx| {
                let root = card_root.upgrade()?;
                let stage_shown = card_showing.get();
                root.update(cx, |root, cx| root.call_card(stage_shown, window, cx))
            });
            let shell = Shell::new(
                &server_id,
                Rc::new(CoreSource::new(core.clone())),
                Route::Home,
                content,
                connection,
                window,
                cx,
            )
            .with_instance_label(instance_label)
            .with_last_channels(last_channels)
            .with_voice_bar(bar)
            .with_call_card(card)
            .with_route_sidebar(route_sidebar)
            .with_route_aside(route_aside)
            .with_update_banner(root_update_banner)
            .with_app_notice(settings_notice);
            match leave {
                Some(leave) => shell.with_leave_community(leave),
                None => shell,
            }
        });
        self._subscriptions
            .push(cx.subscribe_in(&shell, window, Self::on_shell_event));
        let followed = shell.clone();
        self.server_root
            .update(cx, |server, _| server.shell = Some(followed));
        if let Some(view) = self.servers_view(cx) {
            shell.update(cx, |shell, cx| shell.set_servers(Some(Rc::new(view)), cx));
        }
        shell
    }

    /// What the conversation pane asks of the shell.
    fn on_pane_event(
        &mut self,
        from: &Entity<ConversationPane>,
        event: &PaneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pane(cx).as_ref() != Some(from) {
            return;
        }
        if let PaneEvent::OpenProfile { user_id } = event {
            // The conversation on screen: a channel's community, or none in a DM.
            self.open_profile(user_id.clone(), ProfileFrom::Here, window, cx);
            return;
        }
        if let PaneEvent::RecentEmoji(recent) = event {
            self.remember_recent_emoji(recent.clone(), cx);
            return;
        }
        let Some(shell) = self.shell.clone() else {
            return;
        };
        match event.clone() {
            PaneEvent::SidePanel { panel, over_chat } => {
                if self.pane_side_panel(panel.is_some(), cx) {
                    shell.update(cx, |shell, cx| {
                        if over_chat {
                            shell.set_side_panel_over_chat(panel, cx)
                        } else {
                            shell.set_side_panel(panel, cx)
                        }
                    });
                }
            }
            PaneEvent::OpenDm { dm_id } => shell.update(cx, |shell, cx| {
                shell.navigate(Route::DirectMessage { dm_group_id: dm_id }, cx)
            }),
            PaneEvent::Navigate {
                community_id,
                channel_id,
            } => shell.update(cx, |shell, cx| {
                shell.navigate(
                    Route::Channel {
                        community_id,
                        channel_id,
                    },
                    cx,
                )
            }),
            PaneEvent::PinnedCount(count) => shell.update(cx, |shell, cx| {
                shell.pinned_count = count;
                cx.notify();
            }),
            PaneEvent::OpenProfile { .. } | PaneEvent::RecentEmoji(_) => {}
            PaneEvent::EnableThirdPartyMedia => self.media_set_third_party(true, cx),
            PaneEvent::FocusOpener => {
                if matches!(shell.read(cx).nav().current(), Route::Channel { .. }) {
                    shell.update(cx, |shell, cx| shell.focus_more(window, cx));
                }
            }
        }
    }

    fn on_shell_event(
        &mut self,
        from: &Entity<Shell>,
        event: &ShellEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A waiting server's shell has nothing to ask of the app; where it went is caught up
        // with when it is shown.
        if self.shell.as_ref() != Some(from) {
            if matches!(event, ShellEvent::Navigated(_)) {
                self.note_navigated_away(from, cx);
            }
            return;
        }
        match event {
            ShellEvent::OpenServerCommunity {
                server,
                community_id,
            } => {
                self.open_server_community(server, community_id.clone(), window, cx);
                return;
            }
            ShellEvent::OpenServer { server } => {
                self.show_server(server, window, cx);
                return;
            }
            ShellEvent::AddServer => {
                self.open_add_server(None, None, window, cx);
                return;
            }
            ShellEvent::Server { server, action } => {
                self.server_action(server, *action, window, cx);
                return;
            }
            ShellEvent::PinCommunity { community_id, pin } => {
                self.pin_community(community_id, *pin, cx);
                return;
            }
            ShellEvent::MovePin { from, to } => {
                self.move_pin(from, to, cx);
                return;
            }
            _ => {}
        }
        let Some(core) = self.core(cx) else {
            return;
        };
        match event {
            ShellEvent::OpenServerCommunity { .. }
            | ShellEvent::OpenServer { .. }
            | ShellEvent::AddServer
            | ShellEvent::Server { .. }
            | ShellEvent::PinCommunity { .. }
            | ShellEvent::MovePin { .. } => {}
            ShellEvent::Retry => core.retry_failed(),
            ShellEvent::MarkCommunityRead { .. }
            | ShellEvent::MarkChannelRead { .. }
            | ShellEvent::SetChannelLevel { .. } => self
                .server_root
                .update(cx, |server, cx| server.channel_action(event, window, cx)),
            ShellEvent::SignOut => self.sign_out_pressed(window, cx),
            ShellEvent::OpenShortcuts => self.u9_toggle_sheet(window, cx),
            ShellEvent::OpenAbout => self.open_about(window, cx),
            ShellEvent::LastChannel {
                community_id,
                channel_id,
            } => self.remember_last_channel(community_id, channel_id.as_deref(), cx),
            ShellEvent::Navigated(route) => {
                self.server_root.update(cx, |server, cx| {
                    server.entrance_follows(route.community_id(), cx)
                });
                // What the page shows of every server was not kept up while it was away.
                self.mark_stale(several::Stale::ALL, cx);
                self.inbox_navigated(route, cx);
                self.account_navigated(route, window, cx);
                let max_file_bytes = self.max_file_bytes();
                self.server_root.update(cx, |server, cx| {
                    server.community_navigated(route, max_file_bytes, window, cx);
                    server.admin_navigated(route, window, cx);
                });
                self.media_navigated(route, window, cx);
                self.u9_navigated(route, window, cx);
                self.prejoin_navigated(route, window, cx);
            }
            ShellEvent::OpenCommunitySettings { community_id } => {
                self.server_root.update(cx, |server, cx| {
                    server.open_community_settings(community_id.clone(), None, cx)
                })
            }
            ShellEvent::OpenEntranceSound { community_id } => {
                self.server_root.update(cx, |server, cx| {
                    server.open_entrance_sound(community_id.clone(), window, cx)
                })
            }
            ShellEvent::CreateChannel { community_id } => {
                self.server_root.update(cx, |server, cx| {
                    server.create_channel(community_id.clone(), window, cx)
                })
            }
            ShellEvent::MemberMenu {
                community_id,
                user_id,
                position,
            } => self.server_root.update(cx, |server, cx| {
                server.open_member_menu(
                    community_id.clone(),
                    user_id.clone(),
                    Some(*position),
                    window,
                    cx,
                )
            }),
            ShellEvent::VoicePersonMenu {
                community_id,
                channel_id,
                user_id,
                position,
            } => self.open_voice_person_menu(
                community_id.clone(),
                channel_id.clone(),
                user_id.clone(),
                *position,
                window,
                cx,
            ),
            ShellEvent::CreateCommunity => self.open_create_community(window, cx),
            ShellEvent::OpenProfile { user_id } => {
                self.open_profile(user_id.clone(), ProfileFrom::Here, window, cx)
            }
            ShellEvent::WatchStream { watch, on } => self.set_watching(watch.clone(), *on, cx),
            ShellEvent::OpenNotifications => self
                .server_root
                .update(cx, |server, cx| server.toggle_centre(cx)),
            ShellEvent::OpenInbox => self.inbox_opened(cx),
            // A voice room row's press, for a room you aren't in: join it; the row opens its
            // route as well, so the call view follows.
            ShellEvent::JoinVoice { channel_id } => {
                self.join_from_card(channel_id.clone(), window, cx)
            }
            ShellEvent::OpenPins => {
                if let Some(pane) = self.pane(cx) {
                    pane.update(cx, |pane, cx| pane.show_pins(window, cx));
                }
            }
            ShellEvent::OpenSearch => {
                if let Some(pane) = self.pane(cx) {
                    pane.update(cx, |pane, cx| pane.show_search(window, cx));
                }
            }
            ShellEvent::CloseSidePanel => {
                if self.centre_open(cx) {
                    self.server_root
                        .update(cx, |server, cx| server.close_centre(cx));
                } else if let Some(pane) = self.pane(cx) {
                    pane.update(cx, |pane, cx| pane.close_side(cx));
                }
            }
        }
    }

    /// "Sign out", once confirmed: of the server on screen. Where core has a say, it is asked
    /// first.
    fn sign_out_pressed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // One that is under way has its own dialog.
        if self.leaving.is_some() {
            return;
        }
        let id = self.server_id(cx);
        if self.has_keys_to_ask_about(&id, cx) {
            self.ask_to_leave(id, false, false, window, cx);
        } else {
            self.sign_out(cx);
        }
    }

    fn sign_out(&mut self, cx: &mut Context<Self>) {
        let id = self.server_id(cx);
        self.sign_out_of(&id, cx);
    }

    pub(super) fn sign_out_of(&mut self, id: &ServerId, cx: &mut Context<Self>) {
        if let Some(core) = self.server_root_of(id, cx).and_then(|s| s.read(cx).core())
            && let semaphore_core::model::SessionState::SignedIn { me } = core.session()
        {
            self.signed_out_of.insert(id.clone(), me.id);
        }
        let only = self.has_several().then(|| id.clone());
        self.cancel_downloads(only.as_ref(), cx);
        let services = self
            .server_root_of(id, cx)
            .and_then(|server| server.read(cx).services.clone());
        if let Some(services) = services {
            let core = services.core.clone();
            services.exec.fire(async move {
                if let Err(error) = core.sign_out().await {
                    log::warn!("signing out: {error}");
                }
            });
        }
        cx.notify();
    }
}

impl AppRoot {
    fn voice_request(&mut self, ask: VoiceRequest, window: &mut Window, cx: &mut Context<Self>) {
        // What opens a screen of the call's server shows that server first.
        if matches!(
            ask,
            VoiceRequest::OpenCapture
                | VoiceRequest::OpenDevices
                | VoiceRequest::OpenCallView
                | VoiceRequest::ToggleSoundboard(true)
                | VoiceRequest::OpenParticipantMenu { .. }
        ) {
            self.show_call_server(window, cx);
        }
        match ask {
            VoiceRequest::OpenParticipantMenu { identity, position } => {
                self.open_participant_menu(identity, position, window, cx)
            }
            VoiceRequest::ToggleSoundboard(open) => self.toggle_soundboard(open, cx),
            VoiceRequest::OpenEntranceSound => self.open_call_entrance_sound(window, cx),
            VoiceRequest::OpenCapture => self.open_capture(window, cx),
            VoiceRequest::Redraw => {}
            VoiceRequest::OpenDevices => {
                self.open_settings(semaphore_ui::settings::SettingsTab::VoiceVideo, cx)
            }
            VoiceRequest::OpenMore => self.more_open = true,
            VoiceRequest::OpenCallView => self.open_call_view(cx),
            VoiceRequest::CopyChannelLink => self.copy_voice_channel_link(cx),
            VoiceRequest::RememberCallView(prefs) => {
                let stored = crate::voice::stored_call_view(prefs);
                self.update_settings(cx, |settings| settings.call_view = Some(stored));
            }
            VoiceRequest::OpenVoiceDebug => {
                if !self.voice_debug_open() {
                    self.toggle_voice_debug(cx);
                }
            }
            VoiceRequest::Watching { watch, on } => self.set_watching(watch, on, cx),
            VoiceRequest::ScreenShareVolume { identity, percent } => {
                self.set_screen_share_volume(identity, percent, cx)
            }
            VoiceRequest::OpenShareDialog(kind) => {
                let saved = self.settings.get().voice.screen_share;
                let audio_supported = self
                    .services(cx)
                    .is_some_and(|services| services.engine.can_share_system_audio());
                let mode = match kind {
                    PickerKind::System => ShareMode::Portal,
                    PickerKind::Listed => ShareMode::Listed(PickerModel::loading()),
                };
                let mut model = ShareDialogModel::new(
                    saved.resolution.resolution(),
                    saved.fps,
                    saved.audio,
                    audio_supported,
                    mode,
                );
                if self
                    .services(cx)
                    .is_some_and(|services| services.screens.can_repeat())
                {
                    model.offer_again();
                }
                model.upload = upload_estimate(&model);
                self.share = Some(model);
            }
            // Only into a grid still open and still loading: a cancelled one stays closed.
            VoiceRequest::PickerSources(listed) => {
                if let Some(ShareDialogModel {
                    mode: ShareMode::Listed(picker),
                    ..
                }) = &mut self.share
                    && matches!(picker.state, PickerState::Loading)
                {
                    *picker = match listed {
                        Ok(sources) => PickerModel::ready(
                            sources.iter().map(PickerSource::from_capture).collect(),
                        ),
                        Err(why) => PickerModel::failed(why),
                    };
                }
                self.refresh_share_upload();
            }
        }
    }

    /// The share dialog, over the window. Share starts the share and closes it.
    fn share_dialog(
        &self,
        model: &ShareDialogModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let (resolution, fps, audio, tab, select) = (
            this.clone(),
            this.clone(),
            this.clone(),
            this.clone(),
            this.clone(),
        );
        let again = this.clone();
        let (share, cancel) = (this.clone(), this);
        share_dialog(
            model,
            ShareDialogActions {
                on_resolution: Rc::new(move |choice: ShareResolutionChoice, _, cx| {
                    resolution
                        .update(cx, |root, cx| {
                            if let Some(model) = &mut root.share {
                                model.set_resolution(choice);
                            }
                            root.refresh_share_upload();
                            root.persist_share_settings(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_fps: Rc::new(move |rate: u32, _, cx| {
                    fps.update(cx, |root, cx| {
                        if let Some(model) = &mut root.share {
                            model.set_fps(rate);
                        }
                        root.refresh_share_upload();
                        root.persist_share_settings(cx);
                        cx.notify();
                    })
                    .ok();
                }),
                on_audio: Rc::new(move |on: bool, _, cx| {
                    audio
                        .update(cx, |root, cx| {
                            if let Some(model) = &mut root.share {
                                model.set_audio(on);
                            }
                            root.persist_share_settings(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_tab: Rc::new(move |kind: CaptureKind, _, cx| {
                    tab.update(cx, |root, cx| {
                        if let Some(ShareDialogModel {
                            mode: ShareMode::Listed(picker),
                            ..
                        }) = &mut root.share
                        {
                            picker.set_tab(kind);
                        }
                        root.refresh_share_upload();
                        cx.notify();
                    })
                    .ok();
                }),
                on_select: Rc::new(move |id: String, _, cx| {
                    select
                        .update(cx, |root, cx| {
                            if let Some(ShareDialogModel {
                                mode: ShareMode::Listed(picker),
                                ..
                            }) = &mut root.share
                            {
                                picker.select(&id);
                            }
                            root.refresh_share_upload();
                            cx.notify();
                        })
                        .ok();
                }),
                on_portal_again: Rc::new(move |same: bool, _, cx| {
                    again
                        .update(cx, |root, cx| {
                            if let Some(model) = &mut root.share {
                                model.set_portal_again(same);
                            }
                            cx.notify();
                        })
                        .ok();
                }),
                on_share: Rc::new(move |_, cx| {
                    share
                        .update(cx, |root, cx| {
                            root.start_share_from_dialog(cx);
                        })
                        .ok();
                }),
                on_cancel: Rc::new(move |_, cx| {
                    cancel
                        .update(cx, |root, cx| {
                            root.share = None;
                            cx.notify();
                        })
                        .ok();
                }),
            },
            window,
            cx,
        )
    }

    /// Works the dialog's upload line out again, after a choice or the source changed.
    fn refresh_share_upload(&mut self) {
        if let Some(model) = &mut self.share {
            model.upload = upload_estimate(model);
        }
    }

    /// Remembers the dialog's choices for the next share, in settings and for the engine.
    fn persist_share_settings(&mut self, cx: &mut Context<Self>) {
        let Some(model) = &self.share else {
            return;
        };
        let settings = share_settings_of(model);
        self.update_settings(cx, |s| s.voice.screen_share = settings);
        self.apply_replay_settings(cx);
    }

    /// Share: closes the dialog and starts the share the dialog describes.
    fn start_share_from_dialog(&mut self, cx: &mut Context<Self>) {
        if !self.share.as_ref().is_some_and(ShareDialogModel::can_share) {
            return;
        }
        let Some(model) = self.share.take() else {
            return;
        };
        let settings = share_settings_of(&model);
        self.update_settings(cx, |s| s.voice.screen_share = settings);
        self.apply_replay_settings(cx);
        if let Some(voice) = &self.voice {
            voice.start_share(model.request());
        }
        cx.notify();
    }

    /// The narrow bar's "more": the screen share, which has no room on the bar, and settings.
    fn more_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let screen = self.stage_model(cx).controls().map(|c| c.screen);
        let recording = self.call_core(cx).is_some_and(|core| {
            matches!(
                core.voice().replay,
                semaphore_core::model::ReplayState::Recording { .. }
            )
        });
        let this = cx.entity().downgrade();
        let (share, settings, close, done) =
            (this.clone(), this.clone(), this.clone(), this.clone());
        let escape = this.clone();
        let capture = this;
        let shut = |root: &mut AppRoot, cx: &mut Context<AppRoot>| {
            root.more_open = false;
            cx.notify();
        };
        Dialog::new("call-options-dialog", "Call options")
            .width(320.)
            .body(
                Menu::new(
                    "Call options",
                    screen
                        .map(|screen| {
                            MenuItem::new("more-share", screen.label.clone(), move |_, cx| {
                                share
                                    .update(cx, |root, cx| {
                                        shut(root, cx);
                                        if let Some(voice) = &root.voice {
                                            voice.toggle_screen_share();
                                        }
                                    })
                                    .ok();
                            })
                            .disabled(!screen.enabled())
                        })
                        .into_iter()
                        .chain(recording.then(|| {
                            // W4: Capture, while the replay buffer records.
                            MenuItem::new("more-capture", "Capture replay", move |window, cx| {
                                capture
                                    .update(cx, |root, cx| {
                                        shut(root, cx);
                                        root.show_call_server(window, cx);
                                        root.open_capture(window, cx);
                                    })
                                    .ok();
                            })
                        }))
                        .chain([MenuItem::new(
                            "more-settings",
                            "Voice settings",
                            move |_, cx| {
                                settings
                                    .update(cx, |root, cx| {
                                        shut(root, cx);
                                        root.open_settings(
                                            semaphore_ui::settings::SettingsTab::VoiceVideo,
                                            cx,
                                        );
                                    })
                                    .ok();
                            },
                        )])
                        .collect::<Vec<_>>(),
                )
                // The dialog's body, not a floating menu: not a layer of its own.
                .inline()
                .on_close({
                    // Escape closes the dialog the menu is; Tab goes on to its Close button.
                    move |reason, _, cx| {
                        if reason == MenuCloseReason::Escape {
                            escape.update(cx, shut).ok();
                        }
                    }
                }),
            )
            .action(
                Button::new("more-done", "Close")
                    .ghost()
                    .on_click(move |_, _, cx| {
                        done.update(cx, shut).ok();
                    }),
            )
            .on_close(move |_, cx| {
                close.update(cx, shut).ok();
            })
    }
}

/// Whether the engine's audio trouble is the microphone's (the speakers' says "speakers:").
fn mic_failed(audio_error: Option<&str>) -> bool {
    audio_error.is_some_and(|error| error.starts_with("microphone:"))
}

/// Core's side of an OS event. On the net runtime: `resume` and `network_changed` reach the socket,
/// which spawns.
fn apply_os_event(core: &Core, event: OsEvent) {
    log::info!("OS: {event:?}");
    match event {
        OsEvent::Suspending => core.suspend(),
        OsEvent::Resumed => {
            // Electron's voice log records wake events too (`system-resume`).
            log::info!(target: "voice", "system-resume");
            core.resume();
        }
        OsEvent::Network(network) => {
            core.network_changed(network);
        }
    }
}

/// The middle column for a route.
#[allow(clippy::too_many_arguments)]
fn content(
    pane: &Entity<ConversationPane>,
    stage: &Entity<VoiceStage>,
    core: &Core,
    root: &WeakEntity<AppRoot>,
    props: &ContentProps,
    window: &mut Window,
    cx: &mut App,
) -> (AnyElement, bool) {
    let sem = cx.sem().clone();
    let placeholder = |title: String, body: &'static str| {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .text_color(sem.role.text_secondary)
            .child(text(Variant::H5, title))
            .child(text(Variant::Body1, body))
            .into_any_element()
    };
    let voice = core.voice();
    let stage_shown = props.call_stage_drawn(&voice);
    let mut pane_drawn = false;
    let element = match (&props.route, &props.channel) {
        (_, Some(channel)) if channel.kind == ChannelKind::Text => {
            let conversation = props.route.conversation();
            if let Some(conversation) = conversation {
                let community = props.route.community_id().map(str::to_owned);
                let channel = Some(channel.clone());
                let take_focus = props.take_focus;
                pane.update(cx, |pane, cx| {
                    pane.show(conversation, community, channel, window, cx);
                    // Opening another conversation focuses the composer; landing on (or clicking)
                    // the one already open has to as well.
                    if take_focus {
                        pane.focus_composer(window, cx);
                    }
                });
                pane_drawn = true;
            }
            pane.clone().into_any_element()
        }
        (_, Some(channel)) if core.voice().channel_id.as_deref() == Some(&channel.id) => {
            stage.clone().into_any_element()
        }
        // UI freeze: WP's pre-join, when it has one.
        (_, Some(channel))
            if let Some(element) = root.upgrade().and_then(|root| {
                root.read(cx)
                    .server_root
                    .read(cx)
                    .prejoin_voice_channel(channel, cx)
            }) =>
        {
            element
        }
        (_, Some(channel)) => {
            let join = root.clone();
            let channel_id = channel.id.clone();
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .text_color(sem.role.text_secondary)
                .child(text(Variant::H5, channel.name.clone()))
                .child(text(Variant::Body1, "You're not in this call."))
                .child(Button::new("voice-join", "Join voice").primary().on_click(
                    move |_, _, cx| {
                        let channel_id = channel_id.clone();
                        join.update(cx, |root, cx| root.join_voice(channel_id, cx))
                            .ok();
                    },
                ))
                .into_any_element()
        }
        (Route::DirectMessage { dm_group_id }, _) => root
            .upgrade()
            .and_then(|root| inbox::dm_conversation(&root, dm_group_id, window, cx))
            .inspect(|_| pane_drawn = true)
            .unwrap_or_else(|| placeholder("Loading".into(), "")),
        (
            route @ (Route::Settings { .. }
            | Route::Profile { .. }
            | Route::ProfileEdit
            | Route::Home
            | Route::Invite { .. }),
            _,
        ) if let Some(element) = root
            .upgrade()
            .and_then(|root| root.read(cx).account_content(route, cx)) =>
        {
            element
        }
        // UI freeze: the new routes' hubs (WA, WU). Until they build a screen, the same
        // placeholder these paths had as `Route::Unbuilt`.
        (route @ Route::Admin { .. }, _)
            if let Some(element) = root
                .upgrade()
                .and_then(|root| root.read(cx).server_root.read(cx).admin_content(route, cx)) =>
        {
            element
        }
        (
            route @ (Route::Friends
            | Route::OwnProfile
            | Route::CreateCommunity
            | Route::ChannelSearch { .. }),
            _,
        ) if let Some(element) = root
            .upgrade()
            .and_then(|root| root.read(cx).u9_content(route, cx)) =>
        {
            element
        }
        (route @ Route::CommunitySettings { .. }, _) => root
            .upgrade()
            .and_then(|root| {
                root.read(cx)
                    .server_root
                    .read(cx)
                    .community_content(route, cx)
            })
            .unwrap_or_else(|| placeholder("Loading".into(), "")),
        // B14: the inbox's quiet centre ("Your inbox"), also for `/notifications` (its Mentions
        // tab); a conversation has its own screen.
        (Route::DirectMessages | Route::Notifications, _) => {
            let open_root = root.clone();
            InboxHome::new()
                .on_new_message(move |window, cx| {
                    open_root
                        .update(cx, |root, cx| {
                            if root.has_several() {
                                root.open_new_message(window, cx);
                            } else {
                                root.server_root
                                    .update(cx, |server, cx| server.open_create_dm(window, cx));
                            }
                        })
                        .ok();
                })
                .into_any_element()
        }
        // A community with no channel chosen is the shell's community home (B12); another
        // community route waits here for its screen.
        (route, None) if route.community_id().is_some() => placeholder("Loading".into(), ""),
        _ => placeholder("Home".into(), "Pick a community from the dock."),
    };
    if !pane_drawn {
        let to = hidden_as(&props.route, props.centre_drawn);
        pane.update(cx, |pane, cx| pane.hide(to, cx));
    }
    (element, stage_shown)
}

/// What a store that never writes is told as; a memory-only store (tests, rigs) is not a fault.
fn settings_notice_for(
    read_only: Option<crate::settings::ReadOnly>,
) -> Option<semaphore_ui::settings::SettingsNotice> {
    use crate::settings::ReadOnly;
    use semaphore_ui::settings::SettingsNotice;
    match read_only? {
        ReadOnly::NewerVersion => Some(SettingsNotice::NewerVersion),
        ReadOnly::Unreadable => Some(SettingsNotice::Unreadable),
        ReadOnly::MemoryOnly => None,
    }
}

/// What becomes of the pane's conversation while `route` draws something else: kept where Back
/// returns to it (#1415), left where it is gone from the screen.
fn hidden_as(route: &Route, centre_drawn: bool) -> Hidden {
    // A phone with the channel list in front.
    if !centre_drawn {
        return Hidden::Covered;
    }
    match route {
        // A voice channel or a row still loading, and the screens over a conversation.
        Route::Channel { .. }
        | Route::ChannelSearch { .. }
        | Route::DirectMessage { .. }
        | Route::Settings { .. }
        | Route::Profile { .. }
        | Route::ProfileEdit
        | Route::OwnProfile
        | Route::Admin { .. }
        | Route::CommunitySettings { .. }
        | Route::Notifications
        | Route::Invite { .. } => Hidden::Covered,
        _ => Hidden::Left,
    }
}

impl Render for AppRoot {
    /// The app under the window's behaviour host: kit overlays are layers of its stack, and focus
    /// that has nowhere else to go is on the root's own handle.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sink = self.root_focus.clone();
        // The window's toast area over the app, at its foot (the root fills the window). The
        // shell's AppFrame places its own (in the main pane), so only the screens without one
        // (sign-in, onboarding, the loader) get this.
        let content = self.render_app(window, cx).into_any_element();
        // The shell has the settings notice in its own banner row; a screen without the shell
        // gets a frame for it (which draws the toast region too).
        let notice = self
            .shell
            .is_none()
            .then(|| self.settings_notice_element(cx.entity().downgrade()))
            .flatten();
        let toasts = self.shell.is_none() && notice.is_none();
        let content = match notice {
            Some(notice) => {
                semaphore_ui::kit::AppFrame::new(div().flex_1().min_h_0().w_full().child(content))
                    .banner(notice)
                    .into_any_element()
            }
            None => content,
        };
        let app = div()
            .size_full()
            .relative()
            .child(content)
            .children(self.crash_notice.dialog.clone())
            .when(toasts, |app| {
                app.child(semaphore_ui::kit::ToastRegion::new())
            });
        semaphore_ui::kit::BehaviourRoot::new(app).focus_sink(&sink)
    }
}

impl AppRoot {
    /// The window's toast queue (`kit::Toasts`): screens' notices go there, never drawn by hand.
    pub(super) fn toasts(&self) -> semaphore_ui::kit::Toasts {
        semaphore_ui::kit::Toasts::for_window(self.window)
    }

    /// The quit question is inside the root, so that push to talk's release is still heard while it
    /// is open, and its last child, so that it is over any dialog that was open already.
    fn render_app(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let question = self.quit_dialog(cx);
        let server = self
            .several
            .dialog
            .as_ref()
            .map(manage::ServerDialog::element);
        let leaving = self.leaving_element(cx);
        self.render_screen(window, cx)
            .children(server)
            .children(leaving)
            .children(question)
    }

    /// A sign-in, retry or loading screen of one server, over the way back to another.
    fn way_back_element(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (server, name) = self.way_back(cx)?;
        if self.pending_add().is_some() {
            return None;
        }
        let back = semaphore_ui::kit::Button::new("servers-back", format!("Back to {name}"))
            .ghost()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show_server(&server, window, cx);
            }));
        Some(div().absolute().top_0().left_0().p(px(12.)).child(back))
    }

    /// Cancel, over the sign-in screens of a server being added.
    fn cancel_add_element(&self, cx: &mut Context<Self>) -> Option<Div> {
        let pending = self.pending_add()?;
        if *pending != self.server_id(cx) {
            return None;
        }
        let cancel = semaphore_ui::kit::Button::new("servers-add-cancel", "Cancel")
            .ghost()
            .on_click(cx.listener(|this, _, window, cx| this.cancel_add_server(window, cx)));
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .p(semaphore_ui::kit::spacing(1.5))
                .child(cancel),
        )
    }

    fn render_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        self.reconcile(window, cx);
        // Window keys (push to talk above all) dispatch along the focus path. Nothing focused means
        // the window's root node, outside this view: give the root the focus so they reach here.
        // This covers the start (and a window that never had focus); a focused element that goes
        // away is the root's `on_focus_out`'s (in `new`), since `focused` still names it then.
        if window.focused(cx).is_none() {
            window.focus(&self.root_focus, cx);
        }
        let sem = cx.sem().clone();
        let root = div()
            .id("app-root")
            .size_full()
            .relative()
            .bg(sem.role.ground)
            .text_color(sem.role.text)
            // Input anywhere in the window, for idle.
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.input_seen(cx)))
            .on_mouse_move(cx.listener(|this, _, _, cx| this.input_seen(cx)))
            .on_scroll(cx.listener(|this, _, _, cx| this.input_seen(cx)))
            // Push to talk listens window-wide, as the web's `window` listeners do. The root holds
            // the focus whenever nothing else does (`render`, `on_focus_out`), so every key's
            // dispatch path starts here. In the capture phase, so our key never reaches the
            // focused element (no click on release, no list swallowing the release); a text
            // field's own keys pass on (`ptt_typing_target`). Whether an event is ours is
            // `voice::ptt::decide`.
            .track_focus(&self.root_focus)
            .capture_key_down(cx.listener(Self::ptt_key_down))
            .capture_key_up(cx.listener(Self::ptt_key_up));
        // The connect step of a server being added stands over the app, which goes on.
        if let Some(adding) = self
            .several
            .adding
            .as_ref()
            .filter(|adding| adding.pending.is_none())
        {
            let screen = adding.screen.clone();
            return root
                .child(screen)
                .children(self.ring_overlay(window, cx))
                .when_some(self.about.clone(), |root, about| root.child(about));
        }
        let root = root.children(self.way_back_element(cx));
        if let Restore::Unreachable { url, error } = self.restore.clone() {
            return root
                .child(self.restore_screen(&url, &error, cx))
                .when_some(self.about.clone(), |root, about| root.child(about));
        }
        if let Restore::TooOld { url, name } = self.restore.clone() {
            return root
                .child(self.too_old_screen(&url, name.as_deref(), cx))
                .when_some(self.about.clone(), |root, about| root.child(about));
        }
        if self.restore == Restore::Running {
            return root
                .flex()
                .items_center()
                .justify_center()
                .child(app_loader("app-restoring"))
                .when_some(self.about.clone(), |root, about| root.child(about));
        }
        let e2ee = self
            .shell
            .is_some()
            .then(|| self.e2ee_overlay(window, cx))
            .flatten();
        if let Some(shell) = &self.shell {
            let mut overlays = self.inbox_overlays(cx);
            overlays.extend(
                self.server_root
                    .update(cx, |server, cx| server.account_overlays(cx)),
            );
            overlays.extend(self.calls_overlays(window, cx));
            overlays.extend(e2ee);
            overlays.extend(self.server_root.read(cx).replay_overlays());
            overlays.extend(self.server_root.update(cx, |server, cx| {
                let mut overlays = server.community_overlays(cx);
                overlays.extend(server.roles_overlays(cx));
                overlays.extend(server.moderation_overlays(cx));
                overlays.extend(server.entrance_overlays());
                overlays.extend(server.admin_overlays(cx));
                overlays
            }));
            overlays.extend(self.media_overlays(cx));
            overlays.extend(self.u9_overlays(cx));
            let share_overlay = self.share.clone().map(|mut share| {
                // Here, so the line follows the length and the server as they are now.
                let records_here = self
                    .services(cx)
                    .is_some_and(|services| services.local_replays.is_some());
                share.replay = records_here.then(|| {
                    let minutes = self.settings.get().voice.replay_minutes;
                    share_replay(&share, minutes, self.call_clip_limit(cx))
                });
                self.share_dialog(&share, window, cx).into_any_element()
            });
            return root
                .child(shell.clone())
                .children(overlays)
                .when(self.more_open, |root| root.child(self.more_dialog(cx)))
                .when_some(share_overlay, |root, share| root.child(share))
                .children(self.viewer.clone())
                .children(self.u9.announce.node("shortcut-announcer", Live::Polite))
                .when_some(self.about.clone(), |root, about| root.child(about));
        }
        if let Some(page) = self.onboarding_page() {
            return root
                .child(page)
                .children(self.cancel_add_element(cx))
                .children(self.ring_overlay(window, cx))
                .when_some(self.about.clone(), |root, about| root.child(about));
        }
        if let Some(auth) = &self.auth {
            let removes = self.pending_add().is_none() && !self.can_change_server(cx);
            auth.update(cx, |auth, cx| auth.set_removes_server(removes, cx));
            let auth = auth.clone();
            return root
                .child(auth)
                .children(self.cancel_add_element(cx))
                .children(self.ring_overlay(window, cx))
                .when_some(self.about.clone(), |root, about| root.child(about));
        }
        root.flex()
            .items_center()
            .justify_center()
            .child(app_loader("app-starting"))
            .when_some(self.about.clone(), |root, about| root.child(about))
    }
}

/// The full-window loader at start and while a session is restored: the old 40 px spinner, named
/// "Loading" for a screen reader (the kit's spinner is decorative without a label).
fn app_loader(id: &'static str) -> Spinner {
    Spinner::new(id).size(IconSize::Xl).label("Loading")
}

#[cfg(test)]
mod mic_failed_tests {
    use super::mic_failed;
    use core::prelude::v1::test;

    #[test]
    fn only_the_microphones_trouble_counts() {
        assert!(mic_failed(Some("microphone: no device")));
        assert!(!mic_failed(Some("speakers: no device")));
        assert!(!mic_failed(None));
    }
}

#[cfg(test)]
mod hidden_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn screens_over_a_conversation_keep_it_and_places_apart_leave_it() {
        let kept = [
            "/community/c/channel/v",
            "/community/c/channel/x/search",
            "/direct-messages/d",
            "/settings",
            "/profile/u",
            "/profile/edit",
            "/profile",
            "/admin/users",
            "/community/c/edit",
            "/notifications",
            "/join/code",
        ];
        let left = [
            "/",
            "/login",
            "/community/c",
            "/direct-messages",
            "/friends",
            "/community/create",
            "/reset-password",
            "/nowhere",
        ];
        for path in kept {
            assert_eq!(
                hidden_as(&Route::parse(path), true),
                Hidden::Covered,
                "{path}"
            );
        }
        for path in left {
            assert_eq!(hidden_as(&Route::parse(path), true), Hidden::Left, "{path}");
        }
        // The channel list in front of a narrow window covers whatever is behind it.
        for path in kept.into_iter().chain(left) {
            assert_eq!(
                hidden_as(&Route::parse(path), false),
                Hidden::Covered,
                "{path}"
            );
        }
    }
}

#[cfg(test)]
mod loader_tests {
    use super::app_loader;
    use core::prelude::v1::test;
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::*;

    struct Loader;

    impl Render for Loader {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(app_loader("app-starting"))
        }
    }

    #[gpui_kit::test]
    fn the_app_start_loader_is_a_status_named_loading(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            semaphore_ui::theme::init(cx);
            semaphore_ui::kit::set_reduced_motion(true, cx);
        });
        let window = cx.add_window(|_, _| Loader);
        let found = cx
            .update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window
                    .find_all_by_role(Role::Status)
                    .iter()
                    .map(|node| {
                        (
                            node.label().unwrap_or_default().to_owned(),
                            node.bounds().size,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .expect("window");
        assert_eq!(found, [("Loading".to_owned(), size(px(24.), px(24.)))]);
    }
}

#[cfg(test)]
mod share_tests {
    use super::*;
    use semaphore_core::model::ShareResolution;
    use std::prelude::rust_2024::test;

    #[test]
    fn every_preset_is_saved_as_itself_and_matches_the_encoders_box() {
        use semaphore_media_livekit::publish::bounds;
        for choice in ShareResolutionChoice::ALL {
            let mut model =
                ShareDialogModel::new(ShareResolution::P1080, 30, false, false, ShareMode::Portal);
            model.set_resolution(choice);
            let saved = share_settings_of(&model);
            assert_eq!(saved.resolution.resolution(), choice.to_core());
            assert_eq!(choice.bounds(), bounds(choice.to_core()), "{choice:?}");
        }
    }

    #[test]
    fn the_upload_line_is_the_encoders_layers_added_up() {
        let sized = |size| PickerSource {
            id: "s".into(),
            name: "Screen".into(),
            kind: semaphore_core::platform::CaptureKind::Screen,
            image: None,
            size,
        };
        let model = |resolution, fps, size| {
            let mut picker = PickerModel::ready(vec![sized(size)]);
            picker.select("s");
            ShareDialogModel::new(resolution, fps, false, false, ShareMode::Listed(picker))
        };
        let figures = |m: &ShareDialogModel| {
            upload_estimate(m).map(|e| (e.bits_per_second, e.width, e.height))
        };
        // 1080p30 (the stories' figure): 5.4 + 1.6 (540p30) + 0.7 (270p15) Mbps.
        let unknown = model(ShareResolution::P1080, 30, None);
        assert_eq!(figures(&unknown), Some((7_700_000, 1920, 1080)));
        assert!(
            upload_estimate(&unknown).is_some_and(|e| e.at_most),
            "a ceiling"
        );
        let qhd = model(ShareResolution::P1440, 60, Some((2560, 1440)));
        assert_eq!(figures(&qhd), Some((17_400_000, 2560, 1440)));
        assert!(upload_estimate(&qhd).is_some_and(|e| !e.at_most));
        // Scaled down to the box, never up.
        let down = model(ShareResolution::P1080, 30, Some((2560, 1440)));
        assert_eq!(figures(&down), Some((7_700_000, 1920, 1080)));
        let up = model(ShareResolution::P2160, 30, Some((1280, 720)));
        assert_eq!(figures(&up).map(|f| (f.1, f.2)), Some((1280, 720)));
        assert_eq!(figures(&model(ShareResolution::Native, 30, None)), None);
        let native = model(ShareResolution::Native, 30, Some((3440, 1440)));
        assert_eq!(figures(&native).map(|f| (f.1, f.2)), Some((3440, 1440)));
    }

    #[test]
    fn the_replay_line_follows_the_quality_length_and_limit() {
        let mut model =
            ShareDialogModel::new(ShareResolution::P1080, 60, true, true, ShareMode::Portal);
        let limit = Some(1024 * 1024 * 1024);
        let line = |model: &ShareDialogModel, minutes, limit| {
            let mut model = model.clone();
            model.replay = Some(share_replay(&model, minutes, limit));
            model.replay_line().unwrap_or_default()
        };
        // The figure the settings give for the same quality.
        assert_eq!(
            share_replay(&model, 20, limit).bits_per_second,
            crate::local_replays::quality_bits(ShareResolution::P1080, 60, true)
        );
        assert!(line(&model, 20, limit).contains("1.4 GB"));
        assert!(line(&model, 20, limit).contains("about 15 minutes"));
        assert!(line(&model, 10, limit).contains("A full 10-minute clip"));
        assert!(!line(&model, 20, None).contains("fit"));
        model.set_fps(30);
        assert!(line(&model, 20, limit).contains("829 MB"));
        model.set_resolution(ShareResolutionChoice::Source);
        assert!(line(&model, 20, limit).contains("depends on the size"));
    }

    #[test]
    fn the_dialog_choices_are_the_saved_defaults_and_the_request() {
        let mut model = ShareDialogModel::new(
            semaphore_core::model::ShareResolution::P720,
            60,
            true,
            true,
            ShareMode::Portal,
        );
        model.set_resolution(ShareResolutionChoice::Source);
        let saved = share_settings_of(&model);
        assert_eq!(saved.resolution, ShareSize::Native);
        assert_eq!(saved.fps, 60);
        assert!(saved.audio);
        assert_eq!(model.request(), saved.request(None));
        assert_eq!(model.request().resolution, ShareResolution::Native);
    }
}

#[cfg(test)]
mod code_sign_in_tests;
#[cfg(test)]
mod crash_notice_tests;
#[cfg(test)]
mod custom_link_tests;
#[cfg(test)]
mod downloads_tests;
#[cfg(test)]
mod entrance_tests;
#[cfg(test)]
mod quit_tests;
#[cfg(test)]
mod reopen_tests;
#[cfg(test)]
mod server_events_tests;
#[cfg(test)]
mod servers_tests;
#[cfg(test)]
mod settings_notice_tests;
#[cfg(test)]
mod several_tests;
