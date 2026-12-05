//! W13's conditions, and the loopback update feed the end-to-end run reads.
//!
//! The rig hosts a manifest and a few bytes of "AppImage" on `127.0.0.1` (the one plain-HTTP
//! exception the manifest's rule allows), and tells the app that it is an AppImage install whose
//! file is the rig's own stand-in in the run's data directory. Nothing on this machine is read or
//! written, and no real release is contacted.
//!
//! ```text
//! wait core w13 state checking|up-to-date|available|downloading|ready|failed
//! wait core w13 banner 9.9.9          # the card shows that version; `none` when nothing is shown
//! expect core w13 restart-asked 1     # the app asked its restart seam this often
//! wait core w13 appimage updated      # running|updated: the file the update replaces
//! expect core w13 checks 2            # the feed was read this many times (a manual check adds one)
//! wait core w13 installer verified    # --update-windows: the restart seam checked the installer
//! expect core w13 installer-args /S /RELAUNCH   # ... and the command line it would run
//! wait core w13 installer-file absent # present|absent: the installer the seam was given
//! wait core w13 downloads 2           # the artifact was fetched this many times
//! ```
//!
//! **`--update-windows`** (`w13-update-windows.steps`) is the Windows installer copy's decision
//! path on Linux: the app is told it is an installer copy (`InstallKind::WindowsInstaller`), the
//! feed lists the `windows-nsis` installer next to a portable zip and an AppImage, and the app
//! downloads only the installer into the run's cache and checks its SHA-256. "Restart to update"
//! then reaches the seam with the ready installer; the seam checks it as the app would before
//! running it (`installer::verify`: folder, hash), records the command line
//! (`installer::command`), runs nothing, and answers that it couldn't start it, so the card shows
//! the failure with the release page. The app then forgets that installer and deletes it, so
//! Retry downloads it again. What only Windows can show (the installer running, the
//! relaunch) is not here.
//!
//! The feed's version is [`UPDATE_VERSION`], newer than anything this workspace builds; the bytes
//! it serves contain [`UPDATE_MARKER`], and the file it replaces starts with [`RUNNING_MARKER`],
//! so `appimage updated` proves the download was verified and put in place.

use anyhow::{Context as _, Result, bail};
use semaphore_platform_desktop::update::{Arch, InstallKind, ReadyAction, Schedule};
use sha2::{Digest as _, Sha256};
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The version the fake feed publishes.
pub(crate) const UPDATE_VERSION: &str = "9.9.9";
/// What the feed's artifact says, so a step can prove the file was replaced.
pub(crate) const UPDATE_MARKER: &str = "w13: the updated AppImage";
/// What the file the update replaces said before.
pub(crate) const RUNNING_MARKER: &str = "w13: the AppImage that was running";

/// Which install the app is told it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flavor {
    /// `--update`: an AppImage in the run's data directory.
    AppImage,
    /// `--update-windows`: the Windows installer copy.
    WindowsInstaller,
}

/// What the restart seam saw of a ready installer.
#[derive(Debug, Clone, Default)]
struct InstallerSeen {
    /// The file the seam was given.
    path: PathBuf,
    /// It was in a private folder and hashed to the manifest's SHA-256, and holds the feed's bytes.
    verified: bool,
    /// The installer command's arguments.
    args: Vec<String>,
}

/// Where the app finds the update: a manifest on loopback, and the file it would replace.
pub(crate) struct UpdateFeed {
    /// `http://127.0.0.1:<port>/latest.json`.
    manifest_url: String,
    /// The stand-in for `$APPIMAGE`, inside the run's data directory.
    appimage: PathBuf,
    /// How often the app asked to restart.
    restarts: Arc<AtomicUsize>,
    /// How often the manifest was fetched.
    checks: Arc<AtomicUsize>,
    /// How often the artifact was fetched.
    downloads: Arc<AtomicUsize>,
    flavor: Flavor,
    /// The stand-in for the installed copy's executable (`--update-windows`); never touched.
    installed_exe: PathBuf,
    installer: Arc<Mutex<Option<InstallerSeen>>>,
}

impl UpdateFeed {
    /// What the app is told about updates, for `AppConfig::update`.
    pub(crate) fn options(&self, cache_dir: PathBuf) -> semaphore_app::update::UpdateOptions {
        semaphore_app::update::UpdateOptions {
            manifest_url: self.manifest_url.clone(),
            install: match self.flavor {
                Flavor::AppImage => InstallKind::AppImage {
                    path: self.appimage.clone(),
                },
                Flavor::WindowsInstaller => InstallKind::WindowsInstaller {
                    exe: self.installed_exe.clone(),
                },
            },
            cache_dir,
            // No waiting in a rig: the check starts at once, and the hourly one never arrives.
            schedule: Schedule {
                settle: Duration::ZERO,
                interval: Duration::from_secs(60 * 60),
            },
            // A loopback override with no key: the policy's unchecked cell, as the app would
            // decide for `SEMAPHORE_UPDATE_URL=http://127.0.0.1:…`.
            signature: semaphore_app::update::signature_for(
                &self.manifest_url,
                semaphore_platform_desktop::update::FeedSource::Override,
                None,
            )
            .expect("no override key to reject"),
        }
    }

    /// Counts a restart request, for the app's restart seam.
    pub(crate) fn restarts(&self) -> Arc<AtomicUsize> {
        self.restarts.clone()
    }

    /// The app's restart seam: counts the request and opens no process. For an installer it
    /// checks the file as the app would before running it, records the command line, and says it
    /// couldn't start it (so the card shows that failure).
    pub(crate) fn restart_seam(&self) -> semaphore_app::RestartApp {
        let restarts = self.restarts();
        let installer = self.installer.clone();
        std::rc::Rc::new(move |action: &ReadyAction, _: &mut gpui_kit::App| {
            restarts.fetch_add(1, Ordering::Relaxed);
            let ReadyAction::Installer { path, sha256, .. } = action else {
                return Ok(());
            };
            use semaphore_platform_desktop::update::installer;
            let verified = installer::verify(path, sha256).is_ok()
                && std::fs::read(path)
                    .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(UPDATE_MARKER));
            let args = installer::command(path)
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            *installer
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()) = Some(InstallerSeen {
                path: path.clone(),
                verified,
                args,
            });
            Err("the rig starts no installer".into())
        })
    }
}

/// Starts the feed and writes the file it would replace, under `dir` (the run's data directory).
pub(crate) fn start(dir: &Path, flavor: Flavor) -> Result<UpdateFeed> {
    // The updater only replaces a file in a folder that is this user's alone, so the stand-in
    // gets one of its own, private whatever the umask.
    let folder = dir.join("appimage");
    std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
    }
    let appimage = folder.join("Semaphore-Chat-Native.AppImage");
    std::fs::write(&appimage, RUNNING_MARKER).with_context(|| appimage.display().to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&appimage, std::fs::Permissions::from_mode(0o755))?;
    }

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("the update feed's port")?;
    let port = listener.local_addr()?.port();
    let body = format!("#!/bin/sh\n# {UPDATE_MARKER}\nexit 0\n").into_bytes();
    let digest = format!("{:x}", Sha256::digest(&body));
    let arch = Arch::X86_64.name();
    let size = body.len();
    let manifest = match flavor {
        Flavor::AppImage => format!(
            r#"{{"version": "{UPDATE_VERSION}", "notes_url": "https://example.org/releases/v{UPDATE_VERSION}",
                "artifacts": [{{"kind": "appimage", "arch": "{arch}", "url": "http://127.0.0.1:{port}/download/AppImage",
                                "sha256": "{digest}", "size": {size}}}]}}"#
        ),
        // The installer next to the other Windows file and an AppImage: only the installer may
        // be fetched (the others' paths answer 404, so fetching one fails the run).
        Flavor::WindowsInstaller => format!(
            r#"{{"version": "{UPDATE_VERSION}", "notes_url": "https://example.org/releases/v{UPDATE_VERSION}",
                "artifacts": [
                  {{"kind": "windows-zip", "arch": "{arch}", "url": "http://127.0.0.1:{port}/download/zip",
                    "sha256": "{digest}", "size": {size}}},
                  {{"kind": "windows-nsis", "arch": "{arch}", "url": "http://127.0.0.1:{port}/download/Semaphore-Chat-Native-Setup-{UPDATE_VERSION}-x64.exe",
                    "sha256": "{digest}", "size": {size}}},
                  {{"kind": "appimage", "arch": "{arch}", "url": "http://127.0.0.1:{port}/download/zip",
                    "sha256": "{digest}", "size": {size}}}]}}"#
        ),
    };
    let artifact_path = match flavor {
        Flavor::AppImage => "/download/AppImage".to_owned(),
        Flavor::WindowsInstaller => {
            format!("/download/Semaphore-Chat-Native-Setup-{UPDATE_VERSION}-x64.exe")
        }
    };
    let checks = Arc::new(AtomicUsize::new(0));
    let counted = checks.clone();
    let downloads = Arc::new(AtomicUsize::new(0));
    let downloaded = downloads.clone();
    std::thread::Builder::new()
        .name("w13-update-feed".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    return;
                };
                match answer(&mut stream, &manifest, &artifact_path, &body) {
                    Some(Served::Manifest) => {
                        counted.fetch_add(1, Ordering::Relaxed);
                    }
                    Some(Served::Artifact) => {
                        downloaded.fetch_add(1, Ordering::Relaxed);
                    }
                    None => {}
                }
            }
        })
        .context("the update feed's thread")?;
    Ok(UpdateFeed {
        manifest_url: format!("http://127.0.0.1:{port}/latest.json"),
        appimage,
        restarts: Arc::new(AtomicUsize::new(0)),
        checks,
        downloads,
        flavor,
        installed_exe: dir
            .join("Programs")
            .join("Semaphore Chat")
            .join("semaphore-app.exe"),
        installer: Arc::default(),
    })
}

/// What a request was answered with.
enum Served {
    Manifest,
    Artifact,
}

/// One request: the manifest, the artifact, or a 404.
fn answer(
    stream: &mut std::net::TcpStream,
    manifest: &str,
    artifact_path: &str,
    body: &[u8],
) -> Option<Served> {
    let mut head = Vec::new();
    let mut buffer = [0u8; 512];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return None,
            Ok(read) => head.extend_from_slice(&buffer[..read]),
        }
        if head.len() > 8 * 1024 {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&head);
    let (status, payload, served): (&str, &[u8], Option<Served>) =
        match text.split_whitespace().nth(1) {
            Some("/latest.json") => ("200 OK", manifest.as_bytes(), Some(Served::Manifest)),
            Some(path) if path == artifact_path => ("200 OK", body, Some(Served::Artifact)),
            _ => ("404 Not Found", b"", None),
        };
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(payload);
    let _ = stream.flush();
    served
}

/// W13's conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum W13 {
    /// `state idle|checking|up-to-date|available|downloading|ready|failed`.
    State(String),
    /// `banner VERSION`: the card shows that version; `none`: no card.
    Banner(Option<String>),
    /// `restart-asked N`: the restart seam was asked at least this often.
    RestartAsked(usize),
    /// `checks N`: the feed's manifest was fetched at least this often.
    Checks(usize),
    /// `appimage running|updated`: what the file the update replaces holds.
    AppImage(String),
    /// `installer verified`: the restart seam was given an installer that passed the app's
    /// checks and holds the feed's bytes.
    InstallerVerified,
    /// `installer-args A B ...`: the installer's command line after its path, exactly.
    InstallerArgs(Vec<String>),
    /// `installer-file present|absent`: whether the installer the seam was given is on disk.
    InstallerFile(bool),
    /// `downloads N`: the artifact was fetched at least this often.
    Downloads(usize),
}

/// The words after `w13`.
pub(crate) fn parse(words: &[&str]) -> Result<W13> {
    Ok(match words {
        [
            "state",
            state @ ("idle" | "checking" | "up-to-date" | "available" | "downloading" | "ready"
            | "failed"),
        ] => W13::State((*state).to_owned()),
        ["banner", "none"] => W13::Banner(None),
        ["banner", version] => W13::Banner(Some((*version).to_owned())),
        ["restart-asked", count] => W13::RestartAsked(
            count
                .parse()
                .map_err(|_| anyhow::anyhow!("not a number: {count}"))?,
        ),
        ["checks", count] => W13::Checks(
            count
                .parse()
                .map_err(|_| anyhow::anyhow!("not a number: {count}"))?,
        ),
        ["appimage", state @ ("running" | "updated")] => W13::AppImage((*state).to_owned()),
        ["installer", "verified"] => W13::InstallerVerified,
        ["installer-file", "present"] => W13::InstallerFile(true),
        ["installer-file", "absent"] => W13::InstallerFile(false),
        ["downloads", count] => W13::Downloads(
            count
                .parse()
                .map_err(|_| anyhow::anyhow!("not a number: {count}"))?,
        ),
        ["installer-args", args @ ..] => {
            W13::InstallerArgs(args.iter().map(|arg| (*arg).to_owned()).collect())
        }
        _ => bail!("unknown w13 condition: {}", words.join(" ")),
    })
}

impl super::Rig {
    pub(crate) fn w13_holds(&mut self, condition: &W13) -> Result<bool> {
        let Some(feed) = &self.update else {
            bail!("w13 conditions need the run to be started with --update");
        };
        match condition {
            W13::State(expected) => {
                let app = self.app()?.clone();
                let status = self.driver.cx.update(|cx| app.read(cx).update_status());
                Ok(state_name(&status) == expected)
            }
            W13::Banner(expected) => {
                let app = self.app()?.clone();
                let status = self
                    .driver
                    .cx
                    .update(|cx| app.read(cx).update_banner_status());
                let shown = status.and_then(|status| match status {
                    semaphore_ui::update::UpdateStatus::Available { version, .. }
                    | semaphore_ui::update::UpdateStatus::Ready { version, .. } => Some(version),
                    _ => None,
                });
                Ok(shown == *expected)
            }
            W13::RestartAsked(count) => Ok(feed.restarts().load(Ordering::Relaxed) >= *count),
            W13::Checks(count) => Ok(feed.checks.load(Ordering::Relaxed) >= *count),
            W13::Downloads(count) => Ok(feed.downloads.load(Ordering::Relaxed) >= *count),
            W13::InstallerVerified | W13::InstallerArgs(_) | W13::InstallerFile(_) => {
                let seen = feed
                    .installer
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .clone();
                Ok(match (condition, seen) {
                    (_, None) => false,
                    (W13::InstallerVerified, Some(seen)) => seen.verified,
                    (W13::InstallerArgs(expected), Some(seen)) => seen.args == *expected,
                    (W13::InstallerFile(present), Some(seen)) => seen.path.exists() == *present,
                    _ => false,
                })
            }
            W13::AppImage(expected) => {
                let read = std::fs::read(&feed.appimage).unwrap_or_default();
                let text = String::from_utf8_lossy(&read);
                Ok(match expected.as_str() {
                    "running" => text.contains(RUNNING_MARKER),
                    _ => text.contains(UPDATE_MARKER) && executable(&feed.appimage),
                })
            }
        }
    }
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(_: &Path) -> bool {
    true
}

fn state_name(status: &semaphore_ui::update::UpdateStatus) -> &'static str {
    use semaphore_ui::update::UpdateStatus;
    match status {
        UpdateStatus::Unknown => "idle",
        UpdateStatus::Checking => "checking",
        UpdateStatus::UpToDate => "up-to-date",
        UpdateStatus::Available { .. } => "available",
        UpdateStatus::Downloading { .. } => "downloading",
        UpdateStatus::Ready { .. } => "ready",
        UpdateStatus::Failed { .. } => "failed",
    }
}
