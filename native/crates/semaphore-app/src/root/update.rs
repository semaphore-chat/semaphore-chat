//! W13: the updater's life in the app.
//!
//! - **Start** (`started`): build the updater from `AppConfig::update` and the net runtime's HTTP
//!   client (the app's one TLS trust), and start the schedule, three seconds from now and then
//!   hourly. A build with no feed, or an install that can't update, starts nothing and keeps the
//!   reason for the settings row. "Check for updates automatically" switches the schedule off.
//! - **States** arrive on a channel from whichever thread the check ran on and become the card in
//!   the shell's notice corner and the settings row's status line.
//! - **Dismiss** is per version (saved in the settings), so a card for 1.4.0 stays away until
//!   1.4.1. A dismissed failure stays away until the next attempt.
//! - **Restart** goes through `AppConfig::restart`, the seam the binary implements: it starts the
//!   new AppImage (which waits for this app's single-instance lock), or the Windows installer
//!   (silent; it starts the app again), and quits, or reports why it couldn't, and the app keeps
//!   running. An installer that can't be started also links the release page. Refused during a
//!   call: restarting would end it.
//!
//! The update itself is `semaphore-platform-desktop`'s: nothing here downloads, hashes or
//! installs.

use super::AppRoot;
use crate::runtime::Exec;
use crate::update::{UpdateStart, WhyNoUpdates};
use gpui_kit::*;
use semaphore_platform_desktop::update::{
    Arch, ReadyAction, UpdateConfig, UpdateState, Updater, drive,
};
use semaphore_ui::update::{UpdateBanner, UpdateBannerEvent, UpdateStatus};
use std::sync::Arc;

pub(super) struct Updates {
    /// `None` when this build doesn't check (`off` says why).
    pub(super) updater: Option<Updater>,
    /// Where a manual check runs.
    pub(super) exec: Option<Exec>,
    pub(super) banner: Option<Entity<UpdateBanner>>,
    pub(super) state: UpdateState,
    /// The version whose card the user put away; saved, so it stays away after a restart.
    dismissed_version: Option<String>,
    /// A failure's message the user put away; this run only.
    dismissed_failure: Option<String>,
    /// The release page a restart failure links, until the updater's next state.
    failure_release_url: Option<String>,
    /// The Windows installer's last silent run failed (its marker was there at start): the first
    /// ready installer is shown as that failure instead, with the release page. With automatic
    /// checks off none would come, so the failure is shown at start.
    install_failed: bool,
    /// Why this build doesn't check for updates.
    pub(super) off: Option<WhyNoUpdates>,
    /// Ends the schedule when the app quits.
    stop: Option<tokio::sync::watch::Sender<bool>>,
    /// What the app menu and the tray were last given.
    pub(super) synced: SyncedActions,
}

/// The app menu's two stateful items (Close to Tray, Check for Updates) as last installed, and
/// the tray's Check for Updates as last sent: a download's progress changes the update state many
/// times a second, and neither the menu bar nor the tray is rebuilt unless one of them changed.
#[derive(Debug, Default)]
pub(super) struct SyncedActions {
    menu: Option<(bool, bool)>,
    tray: Option<bool>,
}

impl SyncedActions {
    /// Whether the menu needs installing for this state; remembers it.
    pub(super) fn menu_changed(&mut self, close_to_tray: bool, updates_enabled: bool) -> bool {
        let next = Some((close_to_tray, updates_enabled));
        let changed = self.menu != next;
        self.menu = next;
        changed
    }

    /// Whether the tray's item needs sending for this state; remembers it.
    pub(super) fn tray_changed(&mut self, updates_enabled: bool) -> bool {
        let changed = self.tray != Some(updates_enabled);
        self.tray = Some(updates_enabled);
        changed
    }
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            updater: None,
            exec: None,
            banner: None,
            state: UpdateState::Idle,
            dismissed_version: None,
            dismissed_failure: None,
            failure_release_url: None,
            install_failed: false,
            off: None,
            stop: None,
            synced: SyncedActions::default(),
        }
    }
}

impl AppRoot {
    /// Starts the updater, if this build and install can update.
    pub(super) fn start_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (UpdateStart::On(options), Some(services)) = (&self.config.update, &self.services)
        else {
            if let UpdateStart::Off(why) = &self.config.update {
                self.updates.off = Some(*why);
            }
            return;
        };
        let Ok(version) = crate::update::current_version() else {
            self.updates.off = Some(WhyNoUpdates::BadVersion);
            return;
        };
        let Some(arch) = Arch::current() else {
            self.updates.off = Some(WhyNoUpdates::UnsupportedInstall);
            return;
        };
        // The TLS trust the app already has: `semaphore-net`'s configuration (the OS store),
        // built when the backend started, so this is cheap and does no I/O. The updater adds its
        // own redirect rule and timeouts.
        let tls = match semaphore_net::tls_client_config() {
            Ok(tls) => tls,
            Err(error) => {
                log::warn!("updates are off: no TLS configuration: {error}");
                self.updates.off = Some(WhyNoUpdates::UnsupportedInstall);
                return;
            }
        };
        let builder =
            reqwest::Client::builder().tls_backend_preconfigured(rustls::ClientConfig::clone(&tls));
        let config = UpdateConfig {
            manifest_url: options.manifest_url.clone(),
            current_version: version,
            install: options.install.clone(),
            cache_dir: options.cache_dir.clone(),
            arch,
            user_agent: format!("Semaphore-Chat-Native/{}", env!("SEMAPHORE_VERSION")),
            signature: options.signature.clone(),
        };
        let updater = match Updater::new(config, builder) {
            Ok(updater) => updater,
            Err(error) => {
                log::warn!("updates are off: no HTTP client: {error}");
                self.updates.off = Some(WhyNoUpdates::UnsupportedInstall);
                return;
            }
        };
        // What an earlier run left: the replaced AppImage (this process proves its successor
        // starts) and a download killed half way.
        self.updates.install_failed = updater.take_install_failure();
        updater.clear_leftovers();
        updater.set_automatic(self.settings.get().auto_update);
        let (sender, receiver) = async_channel::unbounded();
        let activity = self.activity.clone();
        updater.set_sink(Arc::new(move |state| {
            let _ = sender.try_send(state.clone());
            activity.bump();
        }));
        let banner = cx.new(UpdateBanner::new);
        banner.update(cx, |banner, cx| {
            banner.set_manual(!options.install.downloads(), cx)
        });
        self.updates.banner = Some(banner.clone());
        self.updates.dismissed_version = self.settings.get().dismissed_update.clone();
        self._subscriptions
            .push(cx.subscribe_in(&banner, window, Self::on_update_banner));
        cx.spawn(async move |this, cx| {
            while let Ok(state) = receiver.recv().await {
                if this
                    .update(cx, |this, cx| this.on_update_state(state, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let driving = updater.clone();
        let schedule = options.schedule;
        services
            .exec
            .fire(async move { drive(driving, schedule, stopped).await });
        self.updates.exec = Some(services.exec.clone());
        self.updates.stop = Some(stop);
        self.updates.updater = Some(updater);
        if self.updates.install_failed && !self.settings.get().auto_update {
            // Said without asking the network: Retry does that.
            self.updates.install_failed = false;
            self.updates.state = UpdateState::Failed {
                message: "The last update didn't install. Retry to download it and run the installer again."
                    .into(),
                retryable: true,
            };
            self.show_update_banner(cx);
            self.refresh_desktop_tab(cx);
        }
        self.sync_update_actions(cx);
        cx.notify();
    }

    /// Ends the schedule. The updater keeps its state; nothing else is cleaned up.
    pub(super) fn stop_updates(&mut self) {
        if let Some(stop) = self.updates.stop.take() {
            let _ = stop.send(true);
        }
    }

    fn on_update_state(&mut self, state: UpdateState, cx: &mut Context<Self>) {
        self.updates.failure_release_url = None;
        let state = match (self.updates.install_failed, failed_install_notice(&state)) {
            (true, Some((message, release_url))) => {
                // Once: Retry brings "Restart to update" back.
                self.updates.install_failed = false;
                self.updates.failure_release_url = release_url;
                self.updates.dismissed_failure = None;
                UpdateState::Failed {
                    message,
                    retryable: true,
                }
            }
            _ => state,
        };
        self.updates.state = state;
        self.show_update_banner(cx);
        self.sync_update_actions(cx);
        self.refresh_desktop_tab(cx);
        cx.notify();
    }

    /// Whether the settings' Check for updates button is enabled: an updater exists and isn't
    /// already working. The app menu's and the tray's items are enabled with it, exactly.
    pub(crate) fn can_check_for_updates(&self) -> bool {
        self.updates.updater.is_some() && !crate::update::status_of(&self.updates.state).busy()
    }

    /// Puts that state on the app menu's and the tray's Check for Updates, when it changed.
    pub(crate) fn sync_update_actions(&mut self, cx: &mut Context<Self>) {
        let enabled = self.can_check_for_updates();
        let close_to_tray = self.settings.get().close_to_tray;
        self.install_menu(close_to_tray, enabled, cx);
        if let Some(tray) = cx
            .try_global::<crate::desktop::DesktopShell>()
            .and_then(|shell| shell.tray())
            && self.updates.synced.tray_changed(enabled)
        {
            tray.set_updates_enabled(enabled);
        }
    }

    /// Installs the app menu with these two items' states, unless it already has them.
    pub(crate) fn install_menu(&mut self, close_to_tray: bool, enabled: bool, cx: &mut App) {
        if self.updates.synced.menu_changed(close_to_tray, enabled) {
            crate::menu::install(cx, close_to_tray, enabled);
        }
    }

    fn on_update_banner(
        &mut self,
        _: &Entity<UpdateBanner>,
        event: &UpdateBannerEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            UpdateBannerEvent::Dismiss => {
                match crate::update::status_of(&self.updates.state) {
                    UpdateStatus::Available { version, .. }
                    | UpdateStatus::Ready { version, .. } => {
                        self.updates.dismissed_version = Some(version.clone());
                        self.update_settings(cx, |settings| {
                            settings.dismissed_update = Some(version)
                        });
                    }
                    UpdateStatus::Failed { message, .. } => {
                        self.updates.dismissed_failure = Some(message)
                    }
                    _ => {}
                }
                self.show_update_banner(cx);
            }
            UpdateBannerEvent::Retry | UpdateBannerEvent::Download => self.check_for_updates(cx),
            UpdateBannerEvent::Restart => self.restart_to_update(false, cx),
            UpdateBannerEvent::ShowPackage => {
                if let UpdateState::Ready {
                    action: ReadyAction::Package { path, .. },
                    ..
                } = &self.updates.state
                {
                    // The folder, not the package: the user installs it from there.
                    let folder = path.parent().unwrap_or(path).to_owned();
                    crate::open_path(&folder, cx);
                }
            }
            UpdateBannerEvent::ReleaseNotes => {
                let url = match self.banner_status() {
                    Some(UpdateStatus::Available {
                        notes_url: Some(url),
                        ..
                    })
                    | Some(UpdateStatus::Failed {
                        release_url: Some(url),
                        ..
                    }) => url,
                    _ => return,
                };
                crate::open_url(&url, cx);
            }
        }
    }

    /// "Restart to update": never during a call (it would end it); otherwise the binary's seam
    /// starts the new build and quits, or says why it couldn't and the app carries on. While files
    /// are on their way it asks first (`quit`), before anything is started, unless `confirmed`.
    pub(super) fn restart_to_update(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        let in_call = self
            .services
            .as_ref()
            .is_some_and(|services| services.core.voice().room.is_some());
        if in_call {
            self.show_restart_problem(
                "Leave the call first: restarting now would end it. Retry to restart afterwards."
                    .into(),
                cx,
            );
            return;
        }
        let UpdateState::Ready { action, .. } = self.updates.state.clone() else {
            return;
        };
        if !confirmed && self.hold_quit(super::quit::QuitThen::Restart, cx) {
            return;
        }
        let Some(restart) = self.config.restart.clone() else {
            log::warn!(
                "the update is in place but this build has no way to restart: it runs next start"
            );
            return;
        };
        if let Err(problem) = restart(&action, cx) {
            log::warn!("restart to update failed: {problem}");
            // An installer that couldn't start (gone, changed, refused) is not offered again:
            // the file goes, and Retry downloads the release afresh.
            if matches!(action, ReadyAction::Installer { .. })
                && let Some(updater) = &self.updates.updater
            {
                updater.forget_ready();
            }
            let (message, release_url) = restart_problem(&action, &problem);
            self.updates.failure_release_url = release_url;
            self.show_restart_problem(message, cx);
        }
    }

    /// Shows a restart that didn't happen as a failure card. The updater still holds `Ready`, so
    /// Retry (a check) brings the restart button back.
    fn show_restart_problem(&mut self, message: String, cx: &mut Context<Self>) {
        self.updates.state = UpdateState::Failed {
            message,
            retryable: true,
        };
        self.updates.dismissed_failure = None;
        self.show_update_banner(cx);
        self.refresh_desktop_tab(cx);
        cx.notify();
    }

    /// "Check for updates automatically": saved, and the schedule told (on checks at once).
    pub(crate) fn set_auto_update(&mut self, on: bool, cx: &mut Context<Self>) {
        self.update_settings(cx, |settings| settings.auto_update = on);
        if let Some(updater) = &self.updates.updater {
            updater.set_automatic(on);
        }
        self.refresh_desktop_tab(cx);
    }

    /// "Check for updates" in the settings, the app menu or the tray, or Retry or Download on a
    /// card. Asking by hand brings back a card put away earlier.
    pub(crate) fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if !self.can_check_for_updates() {
            return;
        }
        let (Some(updater), Some(exec)) = (self.updates.updater.clone(), self.updates.exec.clone())
        else {
            return;
        };
        self.updates.dismissed_failure = None;
        self.updates.dismissed_version = None;
        self.update_settings(cx, |settings| settings.dismissed_update = None);
        exec.fire(async move {
            updater.check_and_download().await;
        });
        cx.notify();
    }

    /// What the card should show, or `None` when there is nothing (or it was dismissed).
    fn banner_status(&self) -> Option<UpdateStatus> {
        let mut status = crate::update::status_of(&self.updates.state);
        if let UpdateStatus::Failed { release_url, .. } = &mut status {
            release_url.clone_from(&self.updates.failure_release_url);
        }
        (!card_is_hidden(
            &status,
            self.updates.dismissed_version.as_deref(),
            self.updates.dismissed_failure.as_deref(),
        ))
        .then_some(status)
    }

    fn show_update_banner(&mut self, cx: &mut Context<Self>) {
        let status = self.banner_status();
        if let Some(banner) = &self.updates.banner {
            banner.update(cx, |banner, cx| banner.set_status(status, cx));
        }
    }

    /// The shell's notice corner draws this, and nothing at all when there is no card: an empty
    /// element would still take the corner's gap.
    pub(super) fn update_banner_slot(&self) -> semaphore_ui::shell::UpdateBannerSlot {
        let banner = self.updates.banner.clone();
        std::rc::Rc::new(move |_, cx: &mut App| {
            let banner = banner.clone()?;
            banner
                .read(cx)
                .status()
                .is_some()
                .then(|| banner.into_any_element())
        })
    }

    /// The settings row's three facts: what the updater is doing, whether the button does
    /// anything, and why not when it doesn't.
    pub(super) fn desktop_update_row(&self) -> (UpdateStatus, bool, Option<String>) {
        let enabled = self.updates.updater.is_some();
        let status = if enabled {
            crate::update::status_of(&self.updates.state)
        } else {
            UpdateStatus::Unknown
        };
        let note = self.updates.off.map(|why| why.note().to_owned());
        (status, enabled, note)
    }

    /// For the headless rig: what the updater is doing.
    pub fn update_status(&self) -> UpdateStatus {
        crate::update::status_of(&self.updates.state)
    }

    /// For the headless rig: what the card shows, or `None` when nothing (or dismissed).
    pub fn update_banner_status(&self) -> Option<UpdateStatus> {
        self.banner_status()
    }
}

/// What the card says when "Restart to update" couldn't happen, and the release page it links
/// (only when the update can be finished by hand from there). The AppImage is already in place,
/// so it runs on the next start; the Windows installer isn't, so the user is pointed at the
/// release.
fn restart_problem(action: &ReadyAction, problem: &str) -> (String, Option<String>) {
    match action {
        ReadyAction::Installer { release_url, .. } => (
            format!(
                "The installer couldn't be started ({problem}). Retry downloads it again, or get the update from the release page."
            ),
            release_url.clone(),
        ),
        ReadyAction::Restart { .. } | ReadyAction::Package { .. } => (
            format!(
                "The app couldn't restart ({problem}). The update runs the next time you start it."
            ),
            None,
        ),
    }
}

/// For a ready installer, what the card says when the previous silent install of it failed (the
/// installer's marker), and the release page it links. `None` for any other state.
fn failed_install_notice(state: &UpdateState) -> Option<(String, Option<String>)> {
    match state {
        UpdateState::Ready {
            version,
            action: ReadyAction::Installer { release_url, .. },
        } => Some((
            format!(
                "The update to version {version} didn't install. Get it from the release page, or Retry to run the installer again."
            ),
            release_url.clone(),
        )),
        _ => None,
    }
}

/// Whether the card stays away for this state. A version the user dismissed hides every notice
/// about it; a dismissed failure hides only that failure's message, so a new one shows.
fn card_is_hidden(
    status: &UpdateStatus,
    dismissed_version: Option<&str>,
    dismissed_failure: Option<&str>,
) -> bool {
    match status {
        UpdateStatus::Available { version, .. } | UpdateStatus::Ready { version, .. } => {
            dismissed_version == Some(version.as_str())
        }
        UpdateStatus::Failed { message, .. } => dismissed_failure == Some(message.as_str()),
        // A check in flight, up to date, or a build that doesn't check: no card at all.
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::SyncedActions;
    use super::card_is_hidden;
    use super::{failed_install_notice, restart_problem};

    #[test]
    fn a_failed_install_is_told_with_the_release_page() {
        let version = semver::Version::parse("1.4.0").unwrap();
        let ready = super::UpdateState::Ready {
            version: version.clone(),
            action: ReadyAction::Installer {
                path: "C:/cache/updates/Setup.exe".into(),
                sha256: Sha256Digest::from_bytes([1; 32]),
                release_url: Some("https://example.org/releases/v1.4.0".into()),
            },
        };
        assert_eq!(
            failed_install_notice(&ready),
            Some((
                "The update to version 1.4.0 didn't install. Get it from the release page, or Retry to run the installer again."
                    .into(),
                Some("https://example.org/releases/v1.4.0".into())
            ))
        );
        // Only a ready installer carries the notice.
        let appimage = super::UpdateState::Ready {
            version,
            action: ReadyAction::Restart {
                path: "/a.AppImage".into(),
            },
        };
        assert_eq!(failed_install_notice(&appimage), None);
        assert_eq!(failed_install_notice(&super::UpdateState::Checking), None);
    }
    use semaphore_platform_desktop::update::{ReadyAction, Sha256Digest};

    /// An installer that couldn't be started says so and links the release; an AppImage that
    /// couldn't restart is in place, so it says the next start runs it.
    #[test]
    fn a_restart_problem_says_what_happens_next() {
        let installer = ReadyAction::Installer {
            path: "C:/cache/updates/Setup.exe".into(),
            sha256: Sha256Digest::from_bytes([1; 32]),
            release_url: Some("https://example.org/releases/v1.4.0".into()),
        };
        assert_eq!(
            restart_problem(&installer, "access denied"),
            (
                "The installer couldn't be started (access denied). Retry downloads it again, or get the update from the release page."
                    .into(),
                Some("https://example.org/releases/v1.4.0".into())
            )
        );
        let appimage = ReadyAction::Restart {
            path: "/home/mike/Semaphore.AppImage".into(),
        };
        assert_eq!(
            restart_problem(&appimage, "no such file"),
            (
                "The app couldn't restart (no such file). The update runs the next time you start it."
                    .into(),
                None
            )
        );
    }

    /// A download reports progress many times a second; each report re-runs the sync, and only a
    /// changed item rebuilds the menu bar or messages the tray.
    #[test]
    fn the_menu_and_tray_are_rebuilt_only_when_an_item_changes() {
        let mut synced = SyncedActions::default();
        assert!(synced.menu_changed(true, true), "the first install");
        assert!(synced.tray_changed(true), "the first send");
        for _percent in 0..100 {
            assert!(!synced.menu_changed(true, true));
            assert!(!synced.tray_changed(true));
        }
        assert!(synced.menu_changed(true, false), "the updater got busy");
        assert!(synced.tray_changed(false));
        assert!(
            synced.menu_changed(false, false),
            "close to tray turned off"
        );
        assert!(!synced.tray_changed(false), "the tray's item didn't change");
    }
    use semaphore_ui::update::{ReadyHow, UpdateStatus};

    fn available(version: &str) -> UpdateStatus {
        UpdateStatus::Available {
            version: version.into(),
            notes_url: None,
        }
    }

    /// A started app whose updater asks a local feed that never answers.
    struct Started {
        app: crate::root::inbox::tests::AppRig,
        feed: std::net::TcpListener,
    }

    impl Started {
        /// Whether anything connects to the feed within `limit`.
        fn asked(&self, limit: std::time::Duration) -> bool {
            let deadline = std::time::Instant::now() + limit;
            while std::time::Instant::now() < deadline {
                if self.feed.accept().is_ok() {
                    return true;
                }
                std::thread::yield_now();
            }
            false
        }
    }

    /// Starts the app with `install` and no settle time. `prepare` gets the updater's cache
    /// folder and the saved settings before anything starts.
    fn started(
        cx: &mut gpui_kit::TestAppContext,
        name: &str,
        install: semaphore_platform_desktop::update::InstallKind,
        prepare: impl FnOnce(&std::path::Path, &mut crate::settings::Settings),
    ) -> Started {
        use crate::root::inbox::tests::app_rig;
        use crate::root::server::tests::{TestClock, TestSecrets};
        use crate::update::{UpdateOptions, UpdateStart};
        use gpui_kit::AppContext as _;
        use semaphore_platform_desktop::update::{Schedule, SignatureCheck};
        use std::time::Duration;

        let feed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        feed.set_nonblocking(true).unwrap();
        let app = app_rig(cx, false);
        let activity = std::sync::Arc::new(crate::runtime::Activity::default());
        let (mut services, _) = crate::services::test_services(
            semaphore_net::HttpBackend::new(
                std::sync::Arc::new(TestSecrets),
                semaphore_net::ClientInfo::desktop(),
            ),
            std::sync::Arc::new(TestClock),
            activity,
        );
        services.data_dir = std::env::temp_dir().join(format!(
            "semaphore-app-update-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&services.data_dir);
        let cache_dir = services.data_dir.join("cache");
        let options = UpdateOptions {
            manifest_url: format!("http://{}/latest.json", feed.local_addr().unwrap()),
            install,
            cache_dir: cache_dir.clone(),
            schedule: Schedule {
                settle: Duration::ZERO,
                interval: Duration::from_secs(3600),
            },
            signature: SignatureCheck::Off,
        };
        cx.update_window(app.window, |_, window, cx| {
            app.root.update(cx, |root, cx| {
                std::rc::Rc::get_mut(&mut root.config).unwrap().update =
                    UpdateStart::On(Box::new(options));
                root.update_settings(cx, |settings| {
                    settings.voice.openh264 = false;
                    prepare(&cache_dir, settings);
                });
                root.started(services, window, cx);
                // None of these tests reads the updater's states. Its last reference can go on the
                // network's thread, and a channel closing there wakes this test's executor, which
                // fails the test.
                let updater = root.updates.updater.as_ref().expect("updates are on");
                updater.set_sink(std::sync::Arc::new(|_| {}));
            });
        })
        .unwrap();
        Started { app, feed }
    }

    /// The saved switch reaches the updater before its schedule starts, and switching it on
    /// checks at once.
    #[gpui_kit::test]
    fn the_saved_switch_holds_the_schedule_until_switched_on(cx: &mut gpui_kit::TestAppContext) {
        use semaphore_platform_desktop::update::InstallKind;
        use std::time::Duration;

        let rig = started(cx, "switch", InstallKind::WindowsZip, |_, settings| {
            settings.auto_update = false;
        });
        assert!(
            !rig.asked(Duration::from_millis(500)),
            "switched off, yet it asked"
        );
        let root = &rig.app.root;
        root.update(cx, |root, cx| root.set_auto_update(true, cx));
        assert!(
            rig.asked(Duration::from_secs(10)),
            "switching on didn't check"
        );
        assert!(root.read_with(cx, |root, _| root.settings().auto_update));
        root.update(cx, |root, _| root.stop_updates());
    }

    /// With the switch off no check brings the ready installer that carries the failed-install
    /// notice, so it shows at start, asking nothing; Retry asks.
    #[gpui_kit::test]
    fn a_failed_install_shows_at_start_with_the_switch_off(cx: &mut gpui_kit::TestAppContext) {
        use semaphore_platform_desktop::update::{INSTALL_FAILED_MARKER, InstallKind};
        use std::time::Duration;

        let install = InstallKind::WindowsInstaller {
            exe: "C:/Programs/Semaphore Chat/semaphore-app.exe".into(),
        };
        let rig = started(cx, "failed-install", install, |cache_dir, settings| {
            let updates = cache_dir.join("updates");
            std::fs::create_dir_all(&updates).unwrap();
            std::fs::write(updates.join(INSTALL_FAILED_MARKER), "9.9.9").unwrap();
            settings.auto_update = false;
        });
        let root = &rig.app.root;
        let card = root.read_with(cx, |root, _| root.update_banner_status());
        assert!(
            matches!(
                &card,
                Some(UpdateStatus::Failed { message, retryable: true, .. })
                    if message.contains("didn't install")
            ),
            "{card:?}"
        );
        assert!(!rig.asked(Duration::from_millis(500)), "it asked by itself");
        root.update(cx, |root, cx| root.check_for_updates(cx));
        assert!(rig.asked(Duration::from_secs(10)), "Retry didn't check");
        root.update(cx, |root, _| root.stop_updates());
    }

    #[gpui_kit::test]
    fn a_check_by_hand_brings_a_dismissed_version_back(cx: &mut gpui_kit::TestAppContext) {
        use semaphore_platform_desktop::update::InstallKind;

        let rig = started(cx, "dismissed", InstallKind::WindowsZip, |_, settings| {
            settings.auto_update = false;
            settings.dismissed_update = Some("1.4.0".into());
        });
        let root = &rig.app.root;
        root.update(cx, |root, cx| root.check_for_updates(cx));
        root.read_with(cx, |root, _| {
            assert_eq!(root.settings().dismissed_update, None);
            assert_eq!(root.updates.dismissed_version, None);
        });
        root.update(cx, |root, _| root.stop_updates());
    }

    #[test]
    fn a_dismissed_version_stays_away_until_a_newer_one() {
        assert!(card_is_hidden(&available("1.4.0"), Some("1.4.0"), None));
        assert!(!card_is_hidden(&available("1.4.1"), Some("1.4.0"), None));
        assert!(card_is_hidden(
            &UpdateStatus::Ready {
                version: "1.4.0".into(),
                how: ReadyHow::Restart,
            },
            Some("1.4.0"),
            None
        ));
        // No dismissal: the card shows.
        assert!(!card_is_hidden(&available("1.4.0"), None, None));
    }

    #[test]
    fn a_dismissed_failure_hides_that_message_only() {
        let failed = |message: &str| UpdateStatus::Failed {
            message: message.into(),
            retryable: true,
            release_url: None,
        };
        assert!(card_is_hidden(
            &failed("The download stopped after 3 of 4 bytes."),
            None,
            Some("The download stopped after 3 of 4 bytes.")
        ));
        assert!(!card_is_hidden(
            &failed("The update server answered 503."),
            None,
            Some("The download stopped after 3 of 4 bytes.")
        ));
    }

    #[test]
    fn quiet_states_draw_no_card() {
        for status in [
            UpdateStatus::Unknown,
            UpdateStatus::Checking,
            UpdateStatus::UpToDate,
            UpdateStatus::Downloading {
                received: 1,
                total: 2,
            },
        ] {
            assert!(card_is_hidden(&status, None, None), "{status:?}");
        }
    }
}
