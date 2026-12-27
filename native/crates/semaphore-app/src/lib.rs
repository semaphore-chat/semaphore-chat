//! The desktop client, as a library so the headless rig (`rigs/slice`) drives the same code the
//! binary runs.
//!
//! - `runtime`: the Tokio runtime commands run on, and how results return to GPUI's thread.
//! - `services`: building core and its transports off the main thread.
//! - `root`: splash, sign-in or shell, following core's session.
//! - `conversation`: the message list and composer over core.
//! - `voice`: the LiveKit engine wired to core, the stage's controls, video frames.
//! - `desktop`: the window on the desktop: placement, close to tray, the tray, links from the OS.

pub mod conversation;
pub mod crash;
pub mod desktop;
pub mod electron_import;
pub mod files;
pub mod launch;
pub mod local_replays;
pub mod logging;
pub mod memory;
pub mod menu;
pub mod notifier;
pub mod openh264;
pub mod player;
#[cfg(feature = "player")]
pub mod replay_overview;
pub mod root;
pub mod runtime;
pub mod services;
pub mod settings;
pub mod sounds;
pub mod update;
pub mod version;
pub mod viewer;

pub use version::version;

pub mod voice;

use gpui_kit::component::Root;
use gpui_kit::*;
use semaphore_core::platform::{Clock, SecretStore};
use semaphore_ui::messages::TimeFormat;
use std::path::PathBuf;
use std::sync::Arc;

pub use root::AppRoot;
pub use semaphore_platform_desktop::lifecycle::OsEvent;

pub struct AppConfig {
    /// Where the refresh token and device id live: the OS keyring in the app.
    pub secrets: Arc<dyn SecretStore>,
    /// Core's wall clock: the system's in the app. A pending row shows its time.
    pub clock: Arc<dyn Clock>,
    /// Fills in the sign-in screen's server field.
    pub server_url: Option<String>,
    /// The Electron app's server, filled into the same field when `server_url` isn't
    /// (`electron_import::server_to_prefill`). Nothing connects to it by itself.
    pub imported_server: Option<electron_import::ImportedServer>,
    /// How rows show times, and the one clock every relative age is measured from ("5m ago",
    /// "Today", a notification's age). Real time unless the rig pins it, so screenshots compare.
    pub time: TimeFormat,
    /// The list's scrollbar fades on a real clock, so the rig turns it off.
    pub scrollbar: bool,
    /// Where the app keeps what isn't secret: the server signed in to last.
    pub data_dir: PathBuf,
    /// The app's cache folder: what can be made again, or isn't kept, like replay recordings.
    pub cache_dir: PathBuf,
    /// Listen to the OS for sleep and network changes. The rig sends its own.
    pub watch_os: bool,
    /// The call's audio: `None` for the real devices, or the rig's virtual ones.
    pub audio: Option<Arc<dyn semaphore_media_livekit::audio::AudioIo>>,
    /// Cameras and screens: `None` for the platform's, or the rig's fakes.
    pub video_sources: Option<Arc<dyn semaphore_media_livekit::VideoSources>>,
    /// What our screen picker lists: `None` for the platform's (the portal on Wayland).
    pub screen_capture: Option<Arc<dyn semaphore_core::platform::ScreenCapture>>,
    /// The system sound a screen share carries: `None` for the platform's, or the rig's tone.
    pub system_audio: Option<Arc<dyn semaphore_media_livekit::audio::system::SystemAudioCapture>>,
    /// How often voice presence is refreshed: `voice::HEARTBEAT`, or less in the rig.
    pub heartbeat: std::time::Duration,
    /// The local settings, loaded once at start (`SettingsStore::load(&data_dir)`).
    pub settings: settings::SettingsStore,
    /// OS notifications for what core raises: the desktop's (`DesktopServices::notifier`) in the
    /// app, a recorder in the rig, `None` for none.
    pub notifier: Option<Arc<dyn semaphore_core::platform::Notifier>>,
    /// Opens a web address in the system's browser (browser sign-in): `cx.open_url` when `None`,
    /// a recorder in the rig.
    pub open_url: Option<OpenUrl>,
    /// Opens a file or folder the app wrote itself (an attachment opened externally, the logs
    /// folder) with the OS's default app: `cx.open_with_system` when `None`, a recorder in the rig.
    pub open_path: Option<OpenPath>,
    /// The system's file picker (the portal's on Linux, the common dialog on Windows) when `None`;
    /// the rig answers from a queue.
    pub pick_files: Option<PickFiles>,
    /// Where a download goes: the system's save dialog when `None`; the rig answers from a queue.
    pub save_path: Option<SavePath>,
    /// Who opens `semaphore://` links, and registering for them: the desktop's
    /// (`desktop::DesktopLinks`) in the app, a fake in the rig, `None` for "can't tell".
    pub links: Option<Arc<dyn desktop::LinkRegistrar>>,
    /// W13: whether this build and install check for updates, and what it needs to.
    pub update: update::UpdateStart,
    /// W13: "Restart to update", given what the update offers: an AppImage in place (start the
    /// new build), or the Windows installer (run it silently; it starts the app again). The app
    /// starts it and quits (or returns why it couldn't, and keeps running); a rig records that it
    /// was asked.
    pub restart: Option<RestartApp>,
    /// W4: holds off system sleep during a call (`Core::set_keep_awake`): the desktop's
    /// (`DesktopKeepAwake`) in the app, a recorder in the rig, `None` for none. Never the
    /// desktop's in tests or rigs.
    pub keep_awake: Option<Arc<dyn semaphore_core::platform::KeepAwake>>,
    /// How long the whole computer has been idle, for idle presence: the desktop's
    /// (`DesktopIdle`) in the app, a fake in tests, `None` to count only this window's input.
    /// Never the desktop's in tests or rigs.
    pub system_idle: Option<Arc<dyn semaphore_core::platform::SystemIdle>>,
    /// Lets pictures from other sites load from loopback and private addresses. Only the slice
    /// rig sets it (its fake server, which serves the scenario's link images, is on 127.0.0.1);
    /// `main` always passes `false`, and no setting or environment variable reaches it.
    pub media_allow_private: bool,
    /// The crash report the last run left that was not shown yet (`crash::unseen_report`): the
    /// start shows the crash notice for it. `None` in tests and rigs.
    pub crash_report: Option<PathBuf>,
}

/// `AppConfig::open_url`.
pub type OpenUrl = std::rc::Rc<dyn Fn(&str, &mut App)>;

/// `AppConfig::open_path`.
pub type OpenPath = std::rc::Rc<dyn Fn(&std::path::Path, &mut App)>;

/// What a file pick is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickRequest {
    pub multiple: bool,
    /// The dialog's button: "Attach", "Choose".
    pub prompt: &'static str,
}

/// `AppConfig::pick_files`: the paths picked, or `None` when cancelled.
pub type PickFiles = std::rc::Rc<dyn Fn(PickRequest, &mut App) -> Task<Option<Vec<PathBuf>>>>;

/// `AppConfig::restart`: starts the updated build (or the installer) for this ready update and
/// quits, or says why it couldn't (the app then keeps running).
pub type RestartApp = std::rc::Rc<
    dyn Fn(&semaphore_platform_desktop::update::ReadyAction, &mut App) -> Result<(), String>,
>;

/// `AppConfig::save_path`: given the suggested file name, where to save it: `Ok(None)` when the
/// user cancelled (silent), `Err` when the dialog couldn't open.
pub type SavePath = std::rc::Rc<dyn Fn(&str, &mut App) -> Task<Result<Option<PathBuf>, String>>>;

/// The process's file picker, save dialog and browser, from the config: `AppRoot::new` installs
/// them.
pub struct Seams {
    pub pick_files: PickFiles,
    pub save_path: SavePath,
    pub open_url: OpenUrl,
    pub open_path: OpenPath,
}

impl Global for Seams {}

/// Opens the file picker the config chose.
pub fn pick_files(request: PickRequest, cx: &mut App) -> Task<Option<Vec<PathBuf>>> {
    let pick = cx
        .try_global::<Seams>()
        .map(|seams| seams.pick_files.clone())
        .unwrap_or_else(system_pick_files);
    pick(request, cx)
}

/// Asks where to save a download called `name` (made safe first), with the save dialog the
/// config chose.
pub fn ask_save_path(name: &str, cx: &mut App) -> Task<Result<Option<PathBuf>, String>> {
    let save = cx
        .try_global::<Seams>()
        .map(|seams| seams.save_path.clone())
        .unwrap_or_else(system_save_path);
    save(&files::safe_file_name(name), cx)
}

/// The system's save dialog, through GPUI, starting in Downloads ([`files::downloads_dir`]).
pub fn system_save_path() -> SavePath {
    std::rc::Rc::new(|name: &str, cx: &mut App| {
        let chosen = cx.prompt_for_new_path(&files::downloads_dir(), Some(name));
        cx.spawn(async move |_| match chosen.await {
            Ok(Ok(path)) => Ok(path),
            Ok(Err(error)) => Err(error.to_string()),
            Err(error) => Err(error.to_string()),
        })
    })
}

/// Opens `url` in the browser the config chose: http(s) links only
/// ([`semaphore_core::links::is_web_url`]). Anything else (a share, a file, a protocol handler)
/// is refused here, whoever supplied it; local paths the app wrote itself go through
/// [`open_path`].
pub fn open_url(url: &str, cx: &mut App) {
    if !semaphore_core::links::is_web_url(url) {
        log::warn!("not opening {url:?}: only http(s) links are opened");
        return;
    }
    match cx.try_global::<Seams>().map(|seams| seams.open_url.clone()) {
        Some(open) => open(url, cx),
        None => cx.open_url(url),
    }
}

/// Opens a local `path` the app wrote itself with the OS's default app (or file manager, for a
/// folder), through the config's seam. The OS gets the path itself, never a `file://` string, so
/// `#` or `%` in a name can't be read as anything else.
pub fn open_path(path: &std::path::Path, cx: &mut App) {
    match cx
        .try_global::<Seams>()
        .map(|seams| seams.open_path.clone())
    {
        Some(open) => open(path, cx),
        None => cx.open_with_system(path),
    }
}

/// The system's file picker, through GPUI.
pub fn system_pick_files() -> PickFiles {
    std::rc::Rc::new(|request: PickRequest, cx: &mut App| {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: request.multiple,
            prompt: Some(request.prompt.into()),
        });
        cx.spawn(async move |_| match picked.await {
            Ok(Ok(paths)) => paths,
            _ => None,
        })
    })
}

/// Once per process, before the first window.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    semaphore_ui::theme::init(cx);
    semaphore_ui::messages::init(cx);
    root::calls::init(cx);
    menu::init(cx);
}

/// What every window that shows the app needs: lists and video are read in unfocused windows, so
/// neither may be throttled for it.
pub fn window_options(options: WindowOptions) -> WindowOptions {
    semaphore_ui::voice::video_window_options(semaphore_ui::messages::with_list_frame_policy(
        options,
    ))
}

/// The window's root: the kit's `Root`, for its overlays, around the app.
pub fn build_root(
    config: AppConfig,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<Root>, Entity<AppRoot>) {
    let app = cx.new(|cx| AppRoot::new(config, window, cx));
    let root = cx.new(|cx| Root::new(app.clone(), window, cx));
    (root, app)
}

#[cfg(test)]
mod open_tests {
    use super::*;
    use std::cell::RefCell;
    use std::prelude::rust_2024::test;
    use std::rc::Rc;

    type Recorded<T> = Rc<RefCell<Vec<T>>>;

    /// Installs seams that record what reaches the OS opener.
    fn recording(cx: &mut App) -> (Recorded<String>, Recorded<PathBuf>) {
        let (urls, paths) = (
            Rc::new(RefCell::new(Vec::new())),
            Rc::new(RefCell::new(Vec::new())),
        );
        let (u, p) = (urls.clone(), paths.clone());
        cx.set_global(Seams {
            pick_files: Rc::new(|_, _| Task::ready(None)),
            save_path: Rc::new(|_, _| Task::ready(Ok(None))),
            open_url: Rc::new(move |url: &str, _: &mut App| u.borrow_mut().push(url.to_owned())),
            open_path: Rc::new(move |path: &std::path::Path, _: &mut App| {
                p.borrow_mut().push(path.to_owned())
            }),
        });
        (urls, paths)
    }

    /// NAT-3: whatever a server or a message supplies, only http(s) reaches the OS's URL opener;
    /// shares, files and protocol handlers never do.
    #[gpui_kit::test]
    fn only_web_links_reach_the_url_opener(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            let (urls, paths) = recording(cx);
            for refused in [
                "file:///etc/passwd",
                "\\\\h\\s\\x.exe",
                "search-ms:query=x&crumb=location:\\\\attacker\\share",
                "ms-msdt:/id PCWDiagnostic",
                "javascript:alert(1)",
                " https://example.com",
                "ht\ttps://example.com",
                "http:example.com",
                "/home/u/.local/share/semaphore/logs",
            ] {
                open_url(refused, cx);
            }
            assert!(urls.borrow().is_empty(), "opened {:?}", urls.borrow());
            open_url("https://example.com/a", cx);
            assert_eq!(*urls.borrow(), ["https://example.com/a"]);
            assert!(paths.borrow().is_empty());
        });
    }

    #[gpui_kit::test]
    fn local_paths_go_to_the_path_opener(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            let (urls, paths) = recording(cx);
            open_path(std::path::Path::new("/data/open/f1-a#b%20.mp4"), cx);
            assert_eq!(*paths.borrow(), [PathBuf::from("/data/open/f1-a#b%20.mp4")]);
            assert!(urls.borrow().is_empty());
        });
    }
}
