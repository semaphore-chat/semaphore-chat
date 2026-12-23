//! What kind of install this is, and therefore what an update can do.
//!
//! | Install | Detected by | An update |
//! |---|---|---|
//! | AppImage | `$APPIMAGE` names a regular file, this process's executable lies inside `$APPDIR` (so it runs from that image, not from one whose variables leaked to it), and the file's folder is this user's alone and writable | replaces that file and restarts |
//! | .deb | the executable is under `/usr` or `/opt`, is not writable, and the distribution is Debian-like | downloads the package; the user installs it |
//! | .rpm | the same, on a Fedora-like (`dnf`) or SUSE-like (`zypper`) distribution | downloads the package; the user installs it |
//! | Windows installer | the executable sits directly in the folder the installer registered (`InstallLocation` under `HKCU\Software\app.semaphorechat.semaphore`), and that folder is the user's own (owner and access list: [`crate::update::acl`]) | downloads the installer; "Restart to update" runs it silently and it starts the app again |
//! | Windows zip | any other Windows build | downloads nothing: the settings row opens the release page |
//! | anything else | a checkout, a sandbox, a package in a directory a user owns, an unsupported format | never updates |
//!
//! Nothing here reads the environment while deciding: [`InstallEnv::current`] reads it once, and
//! [`InstallEnv::detect`] is a pure function of the fields, so tests and rigs build an
//! environment instead of arranging the machine. Detection never writes anything: writability is
//! a permission check, not a probe file.
//!
//! **Why `$APPDIR` too.** An AppImage's runtime exports `APPIMAGE` and `APPDIR` to everything it
//! starts: a terminal or IDE shipped as an AppImage passes them on to a `.deb` build or a checkout
//! started from it. Trusting `APPIMAGE` alone would rename our download over the *other* app's
//! file. So the AppImage install needs the canonical executable to be under the canonical
//! `APPDIR` (the image's mount); otherwise the variables are ignored and detection carries on as
//! for any other executable.
//!
//! **Why the folder must match too, on Windows.** The registry says where *an* installer copy
//! lives, not that this process is it: a portable zip run on a machine that also has the
//! installed app would otherwise download the installer and replace the other copy. So only an
//! executable directly inside the registered folder counts, and a registered folder others can
//! write is announced only, like the zip: the installer will run from the per-user cache, but the
//! copy it replaces must not be one someone else could have planted.

use crate::update::manifest::{ArtifactKind, Sha256Digest};
use std::path::{Path, PathBuf};

/// The operating system this build runs on, as far as installing goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Windows,
    Other,
}

/// Which package manager family a Linux distribution belongs to, from `/etc/os-release`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageFamily {
    /// Debian, Ubuntu and their derivatives: `dpkg`/`apt`.
    Debian,
    /// Fedora, RHEL and their derivatives: `dnf`.
    Fedora,
    /// openSUSE and SUSE: `zypper`.
    Suse,
    /// An Arch, Alpine, Gentoo or otherwise unrecognised distribution.
    Unknown,
}

/// The command a downloaded .rpm would be installed with, on this distribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RpmManager {
    Dnf,
    Zypper,
}

/// What a `Ready` update offers. The updater never elevates: it either replaced the AppImage, or
/// left a package for the user to install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadyAction {
    /// The AppImage at `path` is the update: restarting runs it.
    Restart { path: PathBuf },
    /// The package at `path` is downloaded: the user installs it with `command`, which is `None`
    /// when no command can name the file ([`InstallKind::command`]).
    Package {
        path: PathBuf,
        command: Option<String>,
    },
    /// The Windows installer at `path` is downloaded and matched `sha256`: restarting runs it
    /// silently ([`crate::update::installer::launch`] checks the hash again first), and it starts
    /// the app again. `release_url` is the release's page, for when it can't be started.
    Installer {
        path: PathBuf,
        sha256: Sha256Digest,
        release_url: Option<String>,
    },
}

/// How this copy of the app was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    /// Run from an AppImage, which is `path`.
    AppImage { path: PathBuf },
    /// Installed from a `.deb`; the executable is `path`.
    Deb { path: PathBuf },
    /// Installed from an `.rpm`; the executable is `path`.
    Rpm { path: PathBuf, manager: RpmManager },
    /// Installed by the Windows installer; the executable is `exe`, in the registered folder.
    WindowsInstaller { exe: PathBuf },
    /// Any other Windows build: the portable zip, or an installer copy that can't be trusted to
    /// update (see the module's notes).
    WindowsZip,
    /// A development build, a sandbox, a package this build doesn't know, or an AppImage it
    /// cannot write. Never updates.
    Unknown,
}

impl InstallKind {
    /// The manifest artifact this install would use.
    pub fn artifact_kind(&self) -> Option<ArtifactKind> {
        match self {
            Self::AppImage { .. } => Some(ArtifactKind::AppImage),
            Self::Deb { .. } => Some(ArtifactKind::Deb),
            Self::Rpm { .. } => Some(ArtifactKind::Rpm),
            Self::WindowsInstaller { .. } => Some(ArtifactKind::WindowsNsis),
            Self::WindowsZip => Some(ArtifactKind::WindowsZip),
            Self::Unknown => None,
        }
    }

    /// Whether an update is downloaded and kept for this install. A Windows zip is not: with no
    /// installer, the app only points at the release page.
    pub fn downloads(&self) -> bool {
        matches!(
            self,
            Self::AppImage { .. }
                | Self::Deb { .. }
                | Self::Rpm { .. }
                | Self::WindowsInstaller { .. }
        )
    }

    /// Whether the app can install the update itself and restart into it ("Restart to update").
    pub fn installs_itself(&self) -> bool {
        matches!(self, Self::AppImage { .. } | Self::WindowsInstaller { .. })
    }

    /// Whether the download replaces the running file in place (an AppImage), keeping the old one
    /// beside it. Every other download goes to the cache.
    pub fn replaces_in_place(&self) -> bool {
        matches!(self, Self::AppImage { .. })
    }

    /// What the UI calls this kind.
    pub fn label(&self) -> &'static str {
        match self {
            Self::AppImage { .. } => "AppImage",
            Self::Deb { .. } => ".deb package",
            Self::Rpm { .. } => ".rpm package",
            Self::WindowsInstaller { .. } => "Windows installer copy",
            Self::WindowsZip => "Windows portable build",
            Self::Unknown => "this installation",
        }
    }

    /// What to tell the user to run, for a package that is downloaded but not installed. `None`
    /// when the path isn't UTF-8: a lossy rendering would name a file that doesn't exist, so the
    /// UI points at the folder instead. `apt install` (not `dpkg -i`) so that a release needing a
    /// new dependency still installs.
    pub fn command(&self, package: &Path) -> Option<String> {
        let quoted = shell_quote(package.to_str()?);
        match self {
            Self::Deb { .. } => Some(format!("sudo apt install {quoted}")),
            Self::Rpm {
                manager: RpmManager::Dnf,
                ..
            } => Some(format!("sudo dnf install {quoted}")),
            Self::Rpm {
                manager: RpmManager::Zypper,
                ..
            } => Some(format!("sudo zypper install {quoted}")),
            _ => None,
        }
    }
}

/// One argument for a shell, single-quoted, with `'` written as `'\''`. Only shown to the user:
/// nothing here runs a command.
fn shell_quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for character in text.chars() {
        if character == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

/// What [`InstallEnv::detect`] decides from. Every field is data so a test can make one up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallEnv {
    pub os: Os,
    /// `$APPIMAGE`, canonical, when it names an absolute path to a regular file.
    pub appimage: Option<PathBuf>,
    /// Whether that file can be replaced safely: its folder is this user's alone
    /// ([`crate::update::download::check_private_dir`]) and this user may write in it.
    pub appimage_writable: bool,
    /// `$APPDIR`, canonical: where the running AppImage is mounted.
    pub appdir: Option<PathBuf>,
    /// This process's executable, canonical.
    pub exe: Option<PathBuf>,
    /// Whether this user may write the executable.
    pub exe_writable: bool,
    pub family: PackageFamily,
    /// Windows: the folder the installer registered (`InstallLocation`), canonical, when the value
    /// is an absolute path to an existing folder.
    pub install_location: Option<PathBuf>,
    /// Whether that folder is this user's own ([`crate::update::download::check_private_dir`]).
    pub install_location_private: bool,
}

impl InstallEnv {
    /// This machine's environment. Reads variables, `/etc/os-release` and permissions; writes
    /// nothing.
    pub fn current() -> Self {
        let os = if cfg!(target_os = "linux") {
            Os::Linux
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Other
        };
        let appimage = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .and_then(|path| std::fs::canonicalize(path).ok())
            .filter(|path| path.is_file());
        let appimage_writable = appimage.as_deref().is_some_and(replaceable);
        let appdir = std::env::var_os("APPDIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .and_then(|path| std::fs::canonicalize(path).ok());
        let exe = std::env::current_exe()
            .ok()
            .map(|exe| std::fs::canonicalize(&exe).unwrap_or(exe));
        let exe_writable = exe.as_deref().is_some_and(writable);
        let family = if os == Os::Linux {
            std::fs::read_to_string("/etc/os-release")
                .map(|text| family_from_os_release(&text))
                .unwrap_or(PackageFamily::Unknown)
        } else {
            PackageFamily::Unknown
        };
        let install_location = if os == Os::Windows {
            registered_install_location()
        } else {
            None
        };
        let install_location_private = install_location.as_deref().is_some_and(|dir| {
            match crate::update::download::check_private_dir(dir) {
                Ok(()) => true,
                Err(reason) => {
                    log::info!("the installed copy is announced only: {reason}");
                    false
                }
            }
        });
        Self {
            os,
            appimage,
            appimage_writable,
            appdir,
            exe,
            exe_writable,
            family,
            install_location,
            install_location_private,
        }
    }

    /// Whether this process is the copy the Windows installer put in its registered folder: the
    /// executable is directly inside it, and the folder is this user's own.
    fn runs_from_installed_copy(&self) -> bool {
        match (&self.install_location, &self.exe) {
            (Some(location), Some(exe)) => {
                self.install_location_private
                    && location.is_absolute()
                    && exe.parent() == Some(location.as_path())
            }
            _ => false,
        }
    }

    /// Whether this process runs from the AppImage its variables name: the executable is inside
    /// the image's mount. Variables inherited from another AppImage fail this.
    fn runs_from_appimage(&self) -> bool {
        match (&self.appdir, &self.exe) {
            (Some(appdir), Some(exe)) => {
                appdir.is_absolute() && appdir.parent().is_some() && exe.starts_with(appdir)
            }
            _ => false,
        }
    }

    /// The install this environment describes.
    pub fn detect(&self) -> InstallKind {
        match self.os {
            Os::Linux => {
                if let Some(path) = &self.appimage
                    && self.runs_from_appimage()
                {
                    // An AppImage that can't be replaced safely is not one we can update: better
                    // to notice nothing than to download 30 MB that cannot (or must not) be
                    // installed.
                    if !self.appimage_writable || !path.is_absolute() {
                        return InstallKind::Unknown;
                    }
                    return InstallKind::AppImage { path: path.clone() };
                }
                // `APPIMAGE` without this process inside its mount was inherited from some other
                // AppImage: ignored, and this executable is judged on its own.
                let Some(exe) = &self.exe else {
                    return InstallKind::Unknown;
                };
                // A writable executable is a checkout (`target/debug`) or a copy someone unpacked
                // into their home: nothing owns it, so no release can replace it.
                if self.exe_writable {
                    return InstallKind::Unknown;
                }
                if !(exe.starts_with("/usr") || exe.starts_with("/opt")) {
                    return InstallKind::Unknown;
                }
                match self.family {
                    PackageFamily::Debian => InstallKind::Deb { path: exe.clone() },
                    PackageFamily::Fedora => InstallKind::Rpm {
                        path: exe.clone(),
                        manager: RpmManager::Dnf,
                    },
                    PackageFamily::Suse => InstallKind::Rpm {
                        path: exe.clone(),
                        manager: RpmManager::Zypper,
                    },
                    PackageFamily::Unknown => InstallKind::Unknown,
                }
            }
            Os::Windows => match &self.exe {
                Some(exe) if self.runs_from_installed_copy() => {
                    InstallKind::WindowsInstaller { exe: exe.clone() }
                }
                _ => InstallKind::WindowsZip,
            },
            Os::Other => InstallKind::Unknown,
        }
    }
}

/// `InstallLocation` under the installer's key (`HKCU\Software\<APP_ID>`, as `installer.nsi`
/// writes it), canonical, when it names an existing folder by an absolute path.
fn registered_install_location() -> Option<PathBuf> {
    #[cfg(windows)]
    let value = crate::links::registry_value(
        &format!(r"Software\{}", crate::links::APP_ID),
        "InstallLocation",
    );
    #[cfg(not(windows))]
    let value: Option<String> = None;
    install_location_from(value)
}

/// [`registered_install_location`]'s rule for the registry's text: absolute, existing, a folder.
fn install_location_from(value: Option<String>) -> Option<PathBuf> {
    value
        .map(|text| PathBuf::from(text.trim()))
        .filter(|path| path.is_absolute())
        .and_then(|path| std::fs::canonicalize(path).ok())
        .filter(|path| path.is_dir())
}

/// The package family an `/etc/os-release` says it is.
pub fn family_from_os_release(text: &str) -> PackageFamily {
    let mut id = None;
    let mut like = None;
    for line in text.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_ascii_lowercase();
        match key.trim() {
            "ID" => id = Some(value),
            "ID_LIKE" => like = Some(value),
            _ => {}
        }
    }
    let family = |name: &str| match name {
        "debian" | "ubuntu" | "linuxmint" | "pop" | "elementary" | "raspbian" | "neon"
        | "zorin" | "mx" | "kali" | "devuan" | "deepin" => Some(PackageFamily::Debian),
        "fedora" | "rhel" | "centos" | "rocky" | "almalinux" | "ol" | "nobara" => {
            Some(PackageFamily::Fedora)
        }
        "opensuse" | "suse" | "sles" | "sled" | "opensuse-leap" | "opensuse-tumbleweed" => {
            Some(PackageFamily::Suse)
        }
        _ => None,
    };
    if let Some(family) = id.as_deref().and_then(family) {
        return family;
    }
    // `ID_LIKE="rhel fedora"`: the first word this build knows wins.
    like.as_deref()
        .into_iter()
        .flat_map(str::split_whitespace)
        .find_map(family)
        .unwrap_or(PackageFamily::Unknown)
}

/// Whether the AppImage at `path` (canonical) may be replaced: its folder is private to this user
/// and writable by them. The rename needs the folder, not the file.
fn replaceable(path: &Path) -> bool {
    let Some(dir) = path.parent() else {
        return false;
    };
    match crate::update::download::check_private_dir(dir) {
        Ok(()) => writable(dir),
        Err(reason) => {
            log::info!("updates are off for this AppImage: {reason}");
            false
        }
    }
}

/// Whether this user may write `path`. A permission check, never a probe write.
#[cfg(target_os = "linux")]
fn writable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` is a live, NUL-terminated string that outlives the call.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(not(target_os = "linux"))]
fn writable(path: &Path) -> bool {
    // Opening for write is the check Windows offers; on Windows a running executable refuses it,
    // which is right: the portable zip is not replaced in place.
    std::fs::OpenOptions::new().write(true).open(path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An environment; with an AppImage, the process runs from its mount.
    fn env(os: Os, appimage: Option<&str>, appimage_writable: bool) -> InstallEnv {
        InstallEnv {
            os,
            appimage: appimage.map(PathBuf::from),
            appimage_writable,
            appdir: appimage.map(|_| PathBuf::from("/tmp/.mount_SemaphXYZ")),
            exe: Some(if appimage.is_some() {
                "/tmp/.mount_SemaphXYZ/usr/bin/semaphore-app".into()
            } else {
                "/usr/bin/semaphore-app".into()
            }),
            exe_writable: false,
            family: PackageFamily::Debian,
            install_location: None,
            install_location_private: false,
        }
    }

    /// `APPIMAGE`/`APPDIR` leaked from another AppImage (a terminal, an IDE) to our .deb build:
    /// the other app's file is never taken for ours.
    #[test]
    fn an_appimage_variable_inherited_from_another_app_is_ignored() {
        let mut leaked = env(Os::Linux, Some("/home/mike/Apps/Terminal.AppImage"), true);
        leaked.appdir = Some("/tmp/.mount_TermiABC".into());
        leaked.exe = Some("/usr/bin/semaphore-app".into());
        assert_eq!(
            leaked.detect(),
            InstallKind::Deb {
                path: "/usr/bin/semaphore-app".into()
            }
        );
        // A checkout started from that terminal: nothing to update at all.
        leaked.exe = Some("/home/mike/semaphore/native/target/debug/semaphore-app".into());
        leaked.exe_writable = true;
        assert_eq!(leaked.detect(), InstallKind::Unknown);
        // No APPDIR at all: not proven to run from the image either.
        let mut no_appdir = env(Os::Linux, Some("/home/mike/Apps/Semaphore.AppImage"), true);
        no_appdir.appdir = None;
        no_appdir.exe = Some("/usr/bin/semaphore-app".into());
        assert_eq!(
            no_appdir.detect(),
            InstallKind::Deb {
                path: "/usr/bin/semaphore-app".into()
            }
        );
        // A prefix that only looks like the mount isn't inside it.
        let mut lookalike = env(Os::Linux, Some("/home/mike/Apps/Semaphore.AppImage"), true);
        lookalike.exe = Some("/tmp/.mount_SemaphXYZ-evil/usr/bin/semaphore-app".into());
        assert_ne!(
            lookalike.detect(),
            InstallKind::AppImage {
                path: "/home/mike/Apps/Semaphore.AppImage".into()
            }
        );
    }

    /// The folder rule as `current()` applies it, on real temporary folders.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_appimage_in_a_shared_folder_is_not_replaceable() {
        use std::os::unix::fs::PermissionsExt as _;
        let base = std::env::temp_dir().join(format!(
            "semaphore-install-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let file = base.join("Semaphore.AppImage");
        std::fs::write(&file, b"x").unwrap();
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(replaceable(&file));
        for mode in [0o770, 0o1777, 0o757] {
            std::fs::set_permissions(&base, std::fs::Permissions::from_mode(mode)).unwrap();
            assert!(!replaceable(&file), "{mode:o}");
        }
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_writable_appimage_updates_itself() {
        let kind = env(
            Os::Linux,
            Some("/home/mike/Apps/Semaphore-Chat-Native.AppImage"),
            true,
        )
        .detect();
        assert_eq!(
            kind,
            InstallKind::AppImage {
                path: "/home/mike/Apps/Semaphore-Chat-Native.AppImage".into()
            }
        );
        assert!(kind.installs_itself());
        assert!(kind.downloads());
        assert_eq!(kind.artifact_kind(), Some(ArtifactKind::AppImage));
        assert_eq!(kind.command(Path::new("/tmp/a")), None);
    }

    #[test]
    fn an_appimage_that_cannot_be_written_is_not_updated() {
        assert_eq!(
            env(Os::Linux, Some("/opt/Semaphore.AppImage"), false).detect(),
            InstallKind::Unknown
        );
        // An `APPIMAGE` that isn't absolute is not a path to replace.
        assert_eq!(
            env(Os::Linux, Some("Semaphore.AppImage"), true).detect(),
            InstallKind::Unknown
        );
    }

    #[test]
    fn a_package_under_usr_or_opt_is_updated_by_downloading_it() {
        let mut debian = env(Os::Linux, None, false);
        assert_eq!(
            debian.detect(),
            InstallKind::Deb {
                path: "/usr/bin/semaphore-app".into()
            }
        );
        debian.family = PackageFamily::Fedora;
        assert_eq!(
            debian.detect(),
            InstallKind::Rpm {
                path: "/usr/bin/semaphore-app".into(),
                manager: RpmManager::Dnf
            }
        );
        debian.family = PackageFamily::Suse;
        assert_eq!(
            debian.detect(),
            InstallKind::Rpm {
                path: "/usr/bin/semaphore-app".into(),
                manager: RpmManager::Zypper
            }
        );
    }

    #[test]
    fn a_checkout_never_updates() {
        let mut checkout = env(Os::Linux, None, false);
        checkout.exe =
            Some("/home/mike/projects/semaphore-chat/native/target/debug/semaphore-app".into());
        checkout.exe_writable = true;
        assert_eq!(checkout.detect(), InstallKind::Unknown);

        // Not writable, but nowhere a package puts it either.
        let mut unpacked = env(Os::Linux, None, false);
        unpacked.exe = Some("/home/mike/Downloads/semaphore-app".into());
        assert_eq!(unpacked.detect(), InstallKind::Unknown);
    }

    #[test]
    fn an_unknown_package_family_never_updates() {
        let mut arch = env(Os::Linux, None, false);
        arch.family = PackageFamily::Unknown;
        assert_eq!(arch.detect(), InstallKind::Unknown);
    }

    /// A Windows environment: `exe` runs, and the installer registered `location`.
    fn windows(exe: &str, location: Option<&str>, private: bool) -> InstallEnv {
        InstallEnv {
            os: Os::Windows,
            appimage: None,
            appimage_writable: false,
            appdir: None,
            exe: Some(PathBuf::from(exe)),
            exe_writable: true,
            family: PackageFamily::Unknown,
            install_location: location.map(PathBuf::from),
            install_location_private: private,
        }
    }

    // Absolute on the OS the tests run on: `C:\...` isn't absolute on Linux.
    #[cfg(windows)]
    const INSTALLED: &str = r"C:\Users\mike\AppData\Local\Programs\Semaphore Chat";
    #[cfg(not(windows))]
    const INSTALLED: &str = "/c/Users/mike/AppData/Local/Programs/Semaphore Chat";

    fn installed_exe() -> String {
        Path::new(INSTALLED)
            .join("semaphore-app.exe")
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn a_portable_windows_copy_notifies_only() {
        // No installer has ever run here.
        let portable = windows(r"C:\Users\mike\Semaphore\semaphore-app.exe", None, false);
        assert_eq!(portable.detect(), InstallKind::WindowsZip);
        assert!(!portable.detect().downloads());
        assert!(!portable.detect().installs_itself());
        assert_eq!(
            portable.detect().artifact_kind(),
            Some(ArtifactKind::WindowsZip)
        );
    }

    #[test]
    fn the_installed_windows_copy_runs_the_installer() {
        let exe = installed_exe();
        let installed = windows(&exe, Some(INSTALLED), true);
        let kind = installed.detect();
        assert_eq!(
            kind,
            InstallKind::WindowsInstaller {
                exe: PathBuf::from(&exe)
            }
        );
        assert!(kind.downloads());
        assert!(kind.installs_itself());
        assert!(!kind.replaces_in_place());
        assert_eq!(kind.artifact_kind(), Some(ArtifactKind::WindowsNsis));
        assert_eq!(kind.label(), "Windows installer copy");
        assert_eq!(kind.command(Path::new("/tmp/a.exe")), None);
    }

    /// The registry names an installed copy, but this process isn't it: a portable zip on a
    /// machine that also has the installed app never replaces the other copy.
    #[test]
    fn a_portable_copy_beside_an_installed_one_is_not_taken_for_it() {
        let portable = windows(
            r"C:\Users\mike\Downloads\semaphore-app.exe",
            Some(INSTALLED),
            true,
        );
        assert_eq!(portable.detect(), InstallKind::WindowsZip);
        // In a subfolder of the registered one: not the installer's file either.
        let nested = Path::new(INSTALLED)
            .join("old")
            .join("semaphore-app.exe")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            windows(&nested, Some(INSTALLED), true).detect(),
            InstallKind::WindowsZip
        );
        // A folder that only starts with the registered name.
        let lookalike = format!("{INSTALLED} Evil");
        let lookalike_exe = Path::new(&lookalike)
            .join("semaphore-app.exe")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            windows(&lookalike_exe, Some(INSTALLED), true).detect(),
            InstallKind::WindowsZip
        );
        // No executable path at all.
        let mut unknown = windows(&installed_exe(), Some(INSTALLED), true);
        unknown.exe = None;
        assert_eq!(unknown.detect(), InstallKind::WindowsZip);
    }

    /// An installed copy in a folder other users can write is announced only.
    #[test]
    fn an_installed_copy_in_a_shared_folder_only_notifies() {
        let shared = windows(&installed_exe(), Some(INSTALLED), false);
        assert_eq!(shared.detect(), InstallKind::WindowsZip);
        // A relative registered location is never trusted.
        let relative = windows(
            "Programs/Semaphore Chat/semaphore-app.exe",
            Some("Programs/Semaphore Chat"),
            true,
        );
        assert_eq!(relative.detect(), InstallKind::WindowsZip);
    }

    /// Linux never reads the installer's registration, whatever the fields say.
    #[test]
    fn the_registration_means_nothing_on_linux() {
        let mut linux = env(Os::Linux, None, false);
        linux.install_location = Some("/usr/bin".into());
        linux.install_location_private = true;
        assert_eq!(
            linux.detect(),
            InstallKind::Deb {
                path: "/usr/bin/semaphore-app".into()
            }
        );
    }

    #[test]
    fn the_registered_location_must_be_an_existing_absolute_folder() {
        assert_eq!(install_location_from(None), None);
        assert_eq!(install_location_from(Some(String::new())), None);
        assert_eq!(install_location_from(Some("relative\\dir".into())), None);
        let dir = std::env::temp_dir();
        let canonical = std::fs::canonicalize(&dir).unwrap();
        assert_eq!(
            install_location_from(Some(format!("  {}  ", dir.display()))),
            Some(canonical)
        );
        // A file is not a folder; a folder that doesn't exist is nothing.
        let file = dir.join(format!("semaphore-install-location-{}", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(
            install_location_from(Some(file.display().to_string())),
            None
        );
        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            install_location_from(Some(file.display().to_string())),
            None
        );
    }

    #[test]
    fn another_os_is_unknown() {
        assert_eq!(env(Os::Other, None, false).detect(), InstallKind::Unknown);
    }

    #[test]
    fn reads_os_release() {
        let table = [
            ("ID=debian\nVERSION_ID=\"12\"\n", PackageFamily::Debian),
            ("ID=ubuntu\nID_LIKE=debian\n", PackageFamily::Debian),
            (
                "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n",
                PackageFamily::Debian,
            ),
            ("ID=fedora\n", PackageFamily::Fedora),
            (
                "ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n",
                PackageFamily::Fedora,
            ),
            (
                "ID=opensuse-leap\nID_LIKE=\"suse opensuse\"\n",
                PackageFamily::Suse,
            ),
            ("ID=arch\n", PackageFamily::Unknown),
            ("ID=linux\nID_LIKE=\"arch\"\n", PackageFamily::Unknown),
            ("", PackageFamily::Unknown),
            ("NAME=\"Not a key=value\"\n", PackageFamily::Unknown),
        ];
        for (text, expected) in table {
            assert_eq!(family_from_os_release(text), expected, "{text:?}");
        }
    }

    #[test]
    fn the_commands_are_what_the_package_managers_take() {
        let package =
            Path::new("/home/mike/.cache/semaphore/updates/semaphore-chat_1.4.0_amd64.deb");
        let deb = InstallKind::Deb {
            path: "/usr/bin/semaphore-app".into(),
        };
        assert_eq!(
            deb.command(package).unwrap(),
            "sudo apt install '/home/mike/.cache/semaphore/updates/semaphore-chat_1.4.0_amd64.deb'"
        );
        let rpm = InstallKind::Rpm {
            path: "/usr/bin/semaphore-app".into(),
            manager: RpmManager::Dnf,
        };
        assert!(
            rpm.command(package)
                .unwrap()
                .starts_with("sudo dnf install '")
        );
        let suse = InstallKind::Rpm {
            path: "/usr/bin/semaphore-app".into(),
            manager: RpmManager::Zypper,
        };
        assert!(
            suse.command(package)
                .unwrap()
                .starts_with("sudo zypper install '")
        );
    }

    #[test]
    fn quotes_a_path_for_the_shell() {
        assert_eq!(shell_quote("/tmp/a.deb"), "'/tmp/a.deb'");
        assert_eq!(shell_quote("/tmp/it's a.deb"), "'/tmp/it'\\''s a.deb'");
    }

    /// A path that isn't UTF-8 gets no command: a lossy one would name another file.
    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_utf8_gets_no_command() {
        use std::os::unix::ffi::OsStrExt as _;
        let path = Path::new(std::ffi::OsStr::from_bytes(b"/home/m\xffke/a.deb"));
        let deb = InstallKind::Deb {
            path: "/usr/bin/semaphore-app".into(),
        };
        assert_eq!(deb.command(path), None);
    }
}
