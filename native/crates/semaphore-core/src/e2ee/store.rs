//! Where one account's keys and state are kept, and the driver of [`super::account`].
//!
//! Private keys go in the platform's secret store, one small entry per account. Everything else
//! goes in one file per account. The file names the current device, so it decides which keys are
//! current.

use std::path::Path;

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::account::{self, Device, Opening, Plan, Stop, Write};
use crate::links::server_address;

/// Whose keys: a user on a server.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Account {
    address: String,
    user: String,
}

impl Account {
    /// `server_url` in any spelling: it is kept in its canonical form.
    pub fn new(server_url: &str, user_id: &str) -> Self {
        Self {
            address: server_address(server_url),
            user: user_id.to_owned(),
        }
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn user(&self) -> &str {
        &self.user
    }

    /// The name of the entry in the secret store.
    pub fn secret_key(&self) -> String {
        format!("e2ee:{}", self.file_stem())
    }

    /// The name of the account's files, without an ending.
    pub fn file_stem(&self) -> String {
        Sha256::digest(format!("{}|{}", self.address, self.user).as_bytes())[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

/// The folder of the account files, under an app's data directory.
pub const STATE_FOLDER: &str = "e2ee";

/// Whether this device has an encryption state file for `user_id` on that server. A look at the
/// file system alone: nothing is read, and no secret store is asked.
pub fn has_state_file(data_dir: &Path, server_url: &str, user_id: &str) -> bool {
    let stem = Account::new(server_url, user_id).file_stem();
    data_dir
        .join(STATE_FOLDER)
        .join(format!("{stem}.json"))
        .exists()
}

/// Why a store didn't do what it was asked. It carries no text: a store's own may hold names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// The secret store is locked or not running. Every try may ask its user to unlock it.
    #[error("the secret store is locked or not available")]
    Locked,
    #[error("the store failed")]
    Failed,
    /// The file is not the one that was read: something else wrote it.
    #[error("the file was changed by someone else")]
    Conflict,
    /// The account is open elsewhere, in this process or another.
    #[error("the account is open elsewhere")]
    OtherRun,
}

/// The device's two stores. Every error says what happened; a store never tries a failed write
/// again by itself, as one that lands later would break the order of the writes.
#[async_trait]
pub trait E2eeStore: Send + Sync {
    /// Takes the account's lock, held until the returned store is dropped and its last write is
    /// done.
    async fn open(&self, who: &Account) -> Result<Box<dyn E2eeAccountStore>, StoreError>;
    /// The file, without the lock: for a reader that writes nothing.
    async fn read_file(&self, who: &Account) -> Result<Option<String>, StoreError>;
    /// The secret, without the lock: for a reader that writes nothing.
    async fn read_secret(&self, who: &Account) -> Result<Option<String>, StoreError>;
}

/// One account's stores, with its lock.
#[async_trait]
pub trait E2eeAccountStore: Send + Sync {
    async fn read_file(&self) -> Result<Option<String>, StoreError>;
    /// Replaces the file as a whole. `expect_saves` is the number the stored file must have,
    /// `None` for no file; another is [`StoreError::Conflict`], and nothing is written.
    async fn write_file(&self, text: String, expect_saves: Option<u64>) -> Result<(), StoreError>;
    async fn delete_file(&self, expect_saves: u64) -> Result<(), StoreError>;
    /// Deletes a file that does not read, which has no number to compare. Only if it holds
    /// exactly `text`, as [`Self::read_file`] gave it; anything else is
    /// [`StoreError::Conflict`]. No file is done already.
    async fn delete_damaged(&self, text: String) -> Result<(), StoreError>;
    async fn read_secret(&self) -> Result<Option<String>, StoreError>;
    async fn write_secret(&self, text: String) -> Result<(), StoreError>;
    async fn delete_secret(&self) -> Result<(), StoreError>;
}

/// Why a plan was not carried out to its end. What is in memory may no longer be what is stored:
/// drop it and [`open`] again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExecuteError {
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The secret store gave back something else than it was given.
    #[error("the secret store does not keep what it is given")]
    KeysUnreadable,
}

/// Does a plan's writes in order, stopping at the first that fails, and gives what is in memory
/// once they are done.
pub async fn execute(
    store: &dyn E2eeAccountStore,
    plan: Plan,
) -> Result<Option<Device>, ExecuteError> {
    for step in &plan.steps {
        let done = match &step.write {
            Write::Expect { saves } => match store.read_file().await {
                // A file without a number is not the one that was read either.
                Ok(read) if read.as_deref().map(account::saves_of) == saves.map(Some) => Ok(()),
                Ok(_) => Err(StoreError::Conflict),
                Err(error) => Err(error),
            },
            Write::Secret(text) => store.write_secret(text.to_string()).await,
            Write::ReadBack(text) => match store.read_secret().await.map(|r| r.map(Zeroizing::new))
            {
                Ok(Some(read)) if *read == **text => Ok(()),
                Ok(_) => return Err(ExecuteError::KeysUnreadable),
                Err(error) => Err(error),
            },
            Write::DeleteSecret => store.delete_secret().await,
            Write::File { text, expect } => store.write_file(text.clone(), *expect).await,
            Write::DeleteFile { expect } => store.delete_file(*expect).await,
            Write::DeleteDamaged(text) => store.delete_damaged(text.clone()).await,
        };
        match done {
            Ok(()) => {}
            Err(_) if step.optional => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(plan.then)
}

/// What opening an account came to.
#[derive(Debug)]
pub enum Opened {
    /// Both stores answered and both are empty: make the first keys ([`account::new_keys`]).
    Nothing,
    Ready(Box<Device>),
    /// The state is loaded and nothing that needs a key can be done.
    Held {
        why: Stop,
        device: Box<Device>,
    },
    Stopped(Stop),
}

/// Reads both places and does what the opening table says. The secret store is not asked when the
/// file already stops everything. An error is a write that failed: open again later.
pub async fn open(store: &dyn E2eeAccountStore, who: &Account) -> Result<Opened, ExecuteError> {
    let file = match account::read_file(who, store.read_file().await) {
        Ok(file) => file,
        Err(why) => return Ok(Opened::Stopped(why)),
    };
    Ok(match account::open(who, file, store.read_secret().await) {
        Opening::MakeKeys => Opened::Nothing,
        Opening::Open(plan) => match execute(store, *plan).await? {
            Some(device) => Opened::Ready(Box::new(device)),
            None => unreachable!("an opening never deletes the file"),
        },
        Opening::Held { why, device } => Opened::Held { why, device },
        Opening::Stopped(why) => Opened::Stopped(why),
    })
}
