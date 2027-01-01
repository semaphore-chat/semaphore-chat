//! Where encryption keys and state are kept on a desktop or phone
//! ([`semaphore_core::e2ee::store`]): private keys through the platform's secret store, on the
//! one thread that touches it, and a file per account under `<data_dir>/e2ee/`.
//!
//! A file is replaced whole, through a temporary file and a rename. An account is open once: a
//! lock file (never deleted) holds off another run of the app, a process-wide set another opener
//! in this one.

use std::collections::HashSet;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use semaphore_core::e2ee::account::saves_of;
use semaphore_core::e2ee::store::{Account, E2eeAccountStore, E2eeStore, StoreError};
use semaphore_core::platform::CoreError;
use tokio::sync::Mutex as AsyncMutex;

use crate::backend::{SecretChange, Secrets};

const FOLDER: &str = "e2ee";

/// The lock files of the accounts open in this process. Some platforms have no file locks, and
/// there the app is one process.
static OPEN: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What a failed file operation was, for the log: its kind, never a path or content.
fn file_failed(what: &str, error: &io::Error) -> StoreError {
    log::warn!("encryption state: {what} failed ({:?})", error.kind());
    StoreError::Failed
}

fn secret_failed(error: CoreError) -> StoreError {
    match error {
        CoreError::Unavailable { .. } => StoreError::Locked,
        _ => StoreError::Failed,
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| StoreError::Failed)?
}

fn read(path: &Path) -> Result<Option<String>, StoreError> {
    match std::fs::read(path) {
        // Not text: an empty one, which reads as damaged.
        Ok(bytes) => Ok(Some(String::from_utf8(bytes).unwrap_or_default())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(file_failed("reading", &error)),
    }
}

/// Makes a rename or a removal last. Windows can't open a folder for this: there a renamed file
/// is flushed itself ([`replace`]).
fn sync_folder(folder: &Path) -> Result<(), StoreError> {
    #[cfg(unix)]
    match File::open(folder).and_then(|folder| folder.sync_all()) {
        // A file system that has no such thing.
        Err(error)
            if !matches!(
                error.kind(),
                io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
            ) =>
        {
            return Err(file_failed("syncing the folder", &error));
        }
        _ => {}
    }
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

fn create_folder(folder: &Path) -> Result<(), StoreError> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    let new = !folder.is_dir();
    builder
        .create(folder)
        .map_err(|error| file_failed("making the folder", &error))?;
    match folder.parent() {
        Some(parent) if new => sync_folder(parent),
        _ => Ok(()),
    }
}

fn options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

fn replace(path: &Path, text: &str) -> Result<(), StoreError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let temp = path.with_extension(format!(
        "json.tmp-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| {
        let mut file = options().create(true).truncate(true).open(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(file_failed("writing", &error));
    }
    #[cfg(windows)]
    options()
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(|error| file_failed("flushing", &error))?;
    sync_folder(path.parent().unwrap_or(path))
}

/// Without file locks only an app that is one process can go on, which is so on Android alone.
fn without_file_locks(error: &io::Error, one_process: bool) -> bool {
    one_process && error.kind() == io::ErrorKind::Unsupported
}

/// Removes what a run that ended in the middle of a write left of the file at `path`. Only with
/// the account's lock.
fn remove_leftovers(path: &Path) {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
    else {
        return;
    };
    let start = format!("{name}.tmp-");
    let removed = std::fs::read_dir(folder).and_then(|entries| {
        for entry in entries {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with(&start) {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    });
    if let Err(error) = removed {
        // Tidying only: the account is no worse for it.
        file_failed("removing leftovers", &error);
    }
}

/// One account's lock, until the last holder is gone: the opened store and every write under way.
struct Held {
    path: PathBuf,
    file: Option<File>,
    /// One file change at a time, and no read past one, also after a caller stopped waiting.
    writing: Arc<AsyncMutex<()>>,
}

impl Held {
    fn take(path: PathBuf) -> Result<Self, StoreError> {
        if !lock(&OPEN).get_or_insert_default().insert(path.clone()) {
            return Err(StoreError::OtherRun);
        }
        let mut held = Self {
            path,
            file: None,
            writing: Arc::default(),
        };
        let file = options()
            .create(true)
            .truncate(false)
            .open(&held.path)
            .map_err(|error| file_failed("opening the lock", &error))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StoreError::OtherRun),
            Err(TryLockError::Error(error))
                if without_file_locks(&error, cfg!(target_os = "android")) => {}
            Err(TryLockError::Error(error)) => return Err(file_failed("locking", &error)),
        }
        held.file = Some(file);
        Ok(held)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // The file's lock first: the next opener in this process must find it free.
        if let Some(file) = self.file.take() {
            // Closing alone may release the lock only later (Windows).
            let _ = file.unlock();
        }
        if let Some(open) = lock(&OPEN).as_mut() {
            open.remove(&self.path);
        }
    }
}

pub(crate) struct DeviceStore {
    folder: PathBuf,
    secrets: Secrets,
}

impl DeviceStore {
    pub(crate) fn new(data_dir: &Path, secrets: Secrets) -> Self {
        Self {
            folder: data_dir.join(FOLDER),
            secrets,
        }
    }

    fn path(&self, who: &Account, ending: &str) -> PathBuf {
        self.folder.join(format!("{}.{ending}", who.file_stem()))
    }
}

#[async_trait]
impl E2eeStore for DeviceStore {
    async fn open(&self, who: &Account) -> Result<Box<dyn E2eeAccountStore>, StoreError> {
        let folder = self.folder.clone();
        let path = self.path(who, "lock");
        let file = self.path(who, "json");
        let held = blocking(move || {
            create_folder(&folder)?;
            let held = Held::take(path)?;
            remove_leftovers(&file);
            Ok(held)
        })
        .await?;
        Ok(Box::new(AccountStore {
            file: self.path(who, "json"),
            key: who.secret_key(),
            secrets: self.secrets.clone(),
            held: Arc::new(held),
        }))
    }

    async fn read_file(&self, who: &Account) -> Result<Option<String>, StoreError> {
        let path = self.path(who, "json");
        blocking(move || read(&path)).await
    }

    async fn read_secret(&self, who: &Account) -> Result<Option<String>, StoreError> {
        self.secrets
            .once(who.secret_key(), SecretChange::Read, None)
            .await
            .map_err(secret_failed)
    }
}

struct AccountStore {
    file: PathBuf,
    key: String,
    secrets: Secrets,
    held: Arc<Held>,
}

impl AccountStore {
    async fn secret(&self, change: SecretChange) -> Result<Option<String>, StoreError> {
        self.secrets
            .once(self.key.clone(), change, Some(self.held.clone()))
            .await
            .map_err(secret_failed)
    }

    /// Work on the file, in turn with all other. The turn and the account's lock stay with the
    /// work until it is done, also when the caller stops waiting.
    async fn on_file<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Path) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        let turn = self.held.writing.clone().lock_owned().await;
        let held = self.held.clone();
        let file = self.file.clone();
        blocking(move || {
            let (_held, _turn) = (held, turn);
            work(&file)
        })
        .await
    }
}

#[async_trait]
impl E2eeAccountStore for AccountStore {
    async fn read_file(&self) -> Result<Option<String>, StoreError> {
        self.on_file(read).await
    }

    async fn write_file(&self, text: String, expect_saves: Option<u64>) -> Result<(), StoreError> {
        self.on_file(move |path| {
            // A file without a number is not the one that was read either.
            if read(path)?.map(|stored| saves_of(&stored)) != expect_saves.map(Some) {
                return Err(StoreError::Conflict);
            }
            replace(path, &text)
        })
        .await
    }

    async fn delete_file(&self, expect_saves: u64) -> Result<(), StoreError> {
        self.on_file(move |path| {
            let Some(stored) = read(path)? else {
                return Ok(());
            };
            if saves_of(&stored) != Some(expect_saves) {
                return Err(StoreError::Conflict);
            }
            std::fs::remove_file(path).map_err(|error| file_failed("removing", &error))?;
            sync_folder(path.parent().unwrap_or(path))
        })
        .await
    }

    async fn delete_damaged(&self, text: String) -> Result<(), StoreError> {
        self.on_file(move |path| {
            let Some(stored) = read(path)? else {
                return Ok(());
            };
            if stored != text {
                return Err(StoreError::Conflict);
            }
            std::fs::remove_file(path).map_err(|error| file_failed("removing", &error))?;
            sync_folder(path.parent().unwrap_or(path))
        })
        .await
    }

    async fn read_secret(&self) -> Result<Option<String>, StoreError> {
        self.secret(SecretChange::Read).await
    }

    async fn write_secret(&self, text: String) -> Result<(), StoreError> {
        self.secret(SecretChange::Write(text)).await.map(drop)
    }

    async fn delete_secret(&self) -> Result<(), StoreError> {
        self.secret(SecretChange::Delete).await.map(drop)
    }
}

#[cfg(test)]
#[path = "e2ee_store_tests.rs"]
mod tests;
