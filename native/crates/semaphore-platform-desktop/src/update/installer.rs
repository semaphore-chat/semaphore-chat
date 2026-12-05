//! Running the downloaded Windows installer: "Restart to update" for an installer copy.
//!
//! The updater downloaded `Semaphore-Chat-Native-Setup-<version>-x64.exe` into the per-user
//! cache (`<cache>/updates`, a folder [`check_private_dir`] accepted) and checked its SHA-256.
//! When the user restarts, [`launch`] checks it all again, on the file it is about to run:
//!
//! 1. the folder is still this user's own (nobody else could have swapped the file);
//! 2. the file is opened (on Windows with sharing that refuses writers and deleters, kept open
//!    until the installer has started, so the bytes checked are the bytes started) and hashes to
//!    the SHA-256 the signed manifest named;
//! 3. it is started detached with the fixed [`INSTALLER_ARGS`] and nothing else: no path, server
//!    or other text from the user or the feed reaches its command line.
//!
//! The installer (`packaging/windows/installer.nsi`) is per-user, so it runs without elevation.
//! In silent mode it waits for this app to quit, closes it if it doesn't, upgrades in place and,
//! given `/RELAUNCH`, starts the installed app again as this user. The app quits right after
//! [`launch`] returns.

use crate::update::download::check_private_dir;
use crate::update::manifest::Sha256Digest;
use sha2::{Digest as _, Sha256};
use std::io::Read as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// The installer's whole command line after its path: silent (`/S`), and start the app when done
/// (`/RELAUNCH`, read with `GetOptions` in the script).
pub const INSTALLER_ARGS: [&str; 2] = ["/S", "/RELAUNCH"];

/// The command that runs `installer`: its fixed flags, its own folder as the working directory
/// (never the install directory, which the upgrade replaces), no inherited standard streams, and
/// on Windows detached from this app's console and process group so it outlives the app.
pub fn command(installer: &Path) -> Command {
    let mut command = Command::new(installer);
    command
        .args(INSTALLER_ARGS)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(folder) = installer.parent() {
        command.current_dir(folder);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        /// `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP`.
        const DETACHED: u32 = 0x0000_0008 | 0x0000_0200;
        command.creation_flags(DETACHED);
    }
    command
}

/// Why the installer wasn't started. The message is the card's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    /// The folder or file isn't safe to run from.
    Unsafe(String),
    /// The file isn't the one the release named.
    HashMismatch,
    /// Reading it, or starting it, failed.
    Io(String),
}

impl std::fmt::Display for LaunchError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsafe(message) | Self::Io(message) => formatter.write_str(message),
            Self::HashMismatch => formatter.write_str(
                "the downloaded installer no longer matches the release's SHA-256, so it was not run",
            ),
        }
    }
}

impl std::error::Error for LaunchError {}

/// Opens `installer` for checking and running: never through a link, and on Windows shared for
/// reading only, so nobody can change or delete it while the handle is open.
fn open(installer: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        /// `FILE_SHARE_READ`: others may read (and so execute) it, not write, rename or delete.
        const SHARE_READ: u32 = 0x1;
        /// `FILE_FLAG_OPEN_REPARSE_POINT`: a link is opened as itself, which `is_file` refuses.
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.share_mode(SHARE_READ);
        options.custom_flags(OPEN_REPARSE_POINT);
    }
    options.open(installer)
}

/// Checks `installer` as [`launch`] does and returns the open handle, which holds the file as
/// checked until it is dropped. Starts nothing.
pub fn verify(installer: &Path, sha256: &Sha256Digest) -> Result<std::fs::File, LaunchError> {
    let folder = installer
        .parent()
        .ok_or_else(|| LaunchError::Unsafe(format!("{} has no folder", installer.display())))?;
    check_private_dir(folder).map_err(LaunchError::Unsafe)?;
    let mut file = open(installer).map_err(|error| {
        LaunchError::Io(format!("cannot open {}: {error}", installer.display()))
    })?;
    let metadata = file.metadata().map_err(|error| {
        LaunchError::Io(format!("cannot inspect {}: {error}", installer.display()))
    })?;
    let link = std::fs::symlink_metadata(installer)
        .map(|named| named.file_type().is_symlink())
        .unwrap_or(true);
    if !metadata.is_file() || link {
        return Err(LaunchError::Unsafe(format!(
            "{} is not a regular file",
            installer.display()
        )));
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            LaunchError::Io(format!("cannot read {}: {error}", installer.display()))
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    if Sha256Digest::from_bytes(hasher.finalize().into()) != *sha256 {
        return Err(LaunchError::HashMismatch);
    }
    Ok(file)
}

/// Checks `installer` against `sha256` and its folder, then starts it with [`command`]. The
/// caller quits once this returns `Ok`; the installer waits for that.
pub fn launch(installer: &Path, sha256: &Sha256Digest) -> Result<Child, LaunchError> {
    let held = verify(installer, sha256)?;
    let child = command(installer).spawn().map_err(|error| {
        LaunchError::Io(format!(
            "{} could not be started: {error}",
            installer.display()
        ))
    });
    // Held until the process exists: the bytes it runs are the bytes hashed.
    drop(held);
    child
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[cfg(unix)]
    fn digest(bytes: &[u8]) -> Sha256Digest {
        Sha256Digest::from_bytes(Sha256::digest(bytes).into())
    }

    #[cfg(unix)]
    /// A private folder of this test's own, removed when dropped.
    struct Folder(std::path::PathBuf);

    #[cfg(unix)]
    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "semaphore-installer-{name}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            }
            Self(path)
        }
    }

    #[cfg(unix)]
    impl Drop for Folder {
        fn drop(&mut self) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
            }
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_command_line_is_the_installer_and_two_fixed_flags() {
        let installer = Path::new("/cache/updates/Semaphore-Chat-Native-Setup-1.4.0-x64.exe");
        let command = command(installer);
        assert_eq!(command.get_program(), installer.as_os_str());
        let args: Vec<&OsStr> = command.get_args().collect();
        assert_eq!(args, ["/S", "/RELAUNCH"]);
        assert_eq!(command.get_current_dir(), Some(Path::new("/cache/updates")));
        // Nothing added to or removed from the environment.
        assert_eq!(command.get_envs().count(), 0);
    }

    /// A stand-in installer: a script that writes its arguments next to itself.
    #[cfg(unix)]
    fn stand_in(folder: &Path) -> (std::path::PathBuf, Vec<u8>) {
        use std::os::unix::fs::PermissionsExt as _;
        let path = folder.join("Semaphore-Chat-Native-Setup-9.9.9-x64.exe");
        let body = b"#!/bin/sh\necho \"$@\" > ran\n".to_vec();
        std::fs::write(&path, &body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        (path, body)
    }

    #[cfg(unix)]
    #[test]
    fn a_matching_installer_runs_with_the_fixed_flags() {
        let folder = Folder::new("runs");
        let (path, body) = stand_in(&folder.0);
        let mut child = launch(&path, &digest(&body)).unwrap();
        assert!(child.wait().unwrap().success());
        let ran = std::fs::read_to_string(folder.0.join("ran")).unwrap();
        assert_eq!(ran, "/S /RELAUNCH\n");
    }

    #[cfg(unix)]
    #[test]
    fn an_installer_whose_hash_differs_is_never_run() {
        let folder = Folder::new("hash");
        let (path, body) = stand_in(&folder.0);
        // Changed after the download was verified: what was checked isn't what is there.
        std::fs::write(&path, b"#!/bin/sh\necho evil > ran\n").unwrap();
        assert_eq!(
            launch(&path, &digest(&body)).unwrap_err(),
            LaunchError::HashMismatch
        );
        assert!(!folder.0.join("ran").exists());
        assert_eq!(
            LaunchError::HashMismatch.to_string(),
            "the downloaded installer no longer matches the release's SHA-256, so it was not run"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_installer_in_a_folder_others_can_write_is_never_run() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = Folder::new("shared");
        let (path, body) = stand_in(&folder.0);
        for mode in [0o777, 0o1777, 0o770] {
            std::fs::set_permissions(&folder.0, std::fs::Permissions::from_mode(mode)).unwrap();
            let error = launch(&path, &digest(&body)).unwrap_err();
            assert!(
                matches!(&error, LaunchError::Unsafe(message) if message.contains("other users")),
                "{mode:o}: {error:?}"
            );
        }
        assert!(!folder.0.join("ran").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_or_a_missing_file_is_never_run() {
        let folder = Folder::new("link");
        let (path, body) = stand_in(&folder.0);
        let link = folder.0.join("link.exe");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(launch(&link, &digest(&body)).is_err());
        let missing = folder.0.join("missing.exe");
        assert!(matches!(
            launch(&missing, &digest(&body)),
            Err(LaunchError::Io(_))
        ));
        assert!(!folder.0.join("ran").exists());
    }

    /// A file that matches but can't be executed: the spawn error is reported, not swallowed.
    #[cfg(unix)]
    #[test]
    fn a_spawn_failure_is_reported() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = Folder::new("spawn");
        let (path, body) = stand_in(&folder.0);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let error = launch(&path, &digest(&body)).unwrap_err();
        assert!(
            matches!(&error, LaunchError::Io(message) if message.contains("could not be started")),
            "{error:?}"
        );
    }

    /// Windows only (the `windows-link` CI job): the lock `verify` holds. While its handle is
    /// open the installer can't be written or renamed, and Windows still starts it.
    #[cfg(windows)]
    #[test]
    fn windows_only_the_checked_installer_is_locked_but_runs() {
        let local = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA");
        let folder =
            Path::new(&local).join(format!("semaphore-installer-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let installer = folder.join("Semaphore-Chat-Native-Setup-9.9.9-x64.exe");
        std::fs::copy(Path::new(&system).join(r"System32\whoami.exe"), &installer).unwrap();
        let sha256 =
            Sha256Digest::from_bytes(Sha256::digest(std::fs::read(&installer).unwrap()).into());

        let held = verify(&installer, &sha256).expect("a private folder and a matching file");
        let write = std::fs::OpenOptions::new().write(true).open(&installer);
        let renamed = std::fs::rename(&installer, folder.join("renamed.exe"));
        let deleted = std::fs::remove_file(&installer);
        // CreateProcess while the handle is held: what `launch` does.
        let spawned = Command::new(&installer)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .and_then(|mut child| child.wait());
        drop(held);
        // And `launch` itself, start to end (whoami rejects /S /RELAUNCH, but it started).
        let launched = launch(&installer, &sha256).and_then(|mut child| {
            child
                .wait()
                .map_err(|error| LaunchError::Io(error.to_string()))
        });
        let wrong = launch(&installer, &Sha256Digest::from_bytes([0; 32])).map(|_| ());
        let _ = std::fs::remove_dir_all(&folder);

        assert!(write.is_err(), "written while held");
        assert!(renamed.is_err(), "renamed while held");
        assert!(deleted.is_err(), "deleted while held");
        assert!(spawned.is_ok(), "{spawned:?}");
        assert!(launched.is_ok(), "{launched:?}");
        assert_eq!(wrong, Err(LaunchError::HashMismatch));
    }
}
