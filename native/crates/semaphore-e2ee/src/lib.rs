//! The part of end-to-end encryption where a mistake is a security bug: who a person's devices
//! are, and how a new one is approved. Pure: no network, clock, storage or logging. Random bytes
//! are passed in. Nothing in any app uses it yet.
//!
//! # What it promises
//!
//! - A [`DeviceLog`] only exists if every entry in it was signed by a device that was on the log
//!   at that point, every added device proved that it holds its key and agreed to be added by
//!   that signer, and it was made for this [`Scope`] (server and user). A server can't write in
//!   it.
//! - A log is only handed out against what the app already knows ([`Known`]): one that is
//!   shorter than, different from, or of another identity than the [`Pinned`] one is refused. A
//!   new identity is reported, never taken over.
//! - The [`approval`] digits of two devices agree only if both saw the same keys, identity and
//!   log head, except with a chance of one in a million for each attempt the approving device
//!   shows.
//!
//! # What it does not promise
//!
//! - The first time a log is seen there is nothing to compare it with. Only people comparing
//!   [`DeviceLog::identity_code`] closes that.
//! - A removed device together with the server can continue the log from before its removal,
//!   toward anyone who has not seen the removal. It can even take the other devices off that
//!   copy. The identity and its code stay the same. The group layer has to close this: devices
//!   in a group send each other the head (number and hash) they hold for each person, inside the
//!   encrypted group, and a difference stops sending and warns.
//! - A server can hold back new entries. A pin only stops going back.
//! - It encrypts nothing.
//! - Our own code here has had no outside review.
//!
//! # Starting again
//!
//! A person who has lost every device starts a new log with a **new** device key. The same key
//! would make the same first entry, so the same identity, and others would see a log that got
//! shorter. [`DeviceLog::first`] refuses a key of the log it replaces when it is given that log,
//! and the server does with [`check_first`].

pub mod approval;
mod log;
mod scope;

pub use log::{
    DeviceLog, Known, LogError, MAX_ACTIVE_DEVICES, MAX_ENTRIES, MAX_ENTRY_BYTES, MAX_LOG_BYTES,
    OpenError, PinError, Pinned, Proposed, check_entry, check_first,
};
pub use scope::{Scope, ScopeError};

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};
use std::fmt;
use zeroize::{Zeroize, Zeroizing};

/// An Ed25519 public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublicKey(pub [u8; 32]);

/// A SHA-256 hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hash(pub [u8; 32]);

/// Names one approval attempt: 16 random bytes from the new device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttemptId(pub [u8; 16]);

/// 32 random bytes that go into one approval attempt. Secret until its owner sends it. Erased
/// from memory when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Random(pub [u8; 32]);

impl fmt::Debug for Random {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Random(..)")
    }
}

impl Drop for Random {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// A device's name: the first 16 bytes of a hash of its key, so a new key is a new device.
pub type DeviceId = [u8; 16];

/// What a device signs or hashes starts with one of these. Each ends in a zero byte, so none is
/// the start of another. The `v1` covers the version of what follows.
mod label {
    pub const ENTRY: &[u8] = b"semaphore e2ee v1 log entry\0";
    pub const PROOF: &[u8] = b"semaphore e2ee v1 key proof\0";
    pub const IDENTITY: &[u8] = b"semaphore e2ee v1 identity\0";
    pub const DEVICE: &[u8] = b"semaphore e2ee v1 device id\0";
    pub const NEW_COMMITMENT: &[u8] = b"semaphore e2ee v1 approval new device commitment\0";
    pub const OLD_COMMITMENT: &[u8] = b"semaphore e2ee v1 approval old device commitment\0";
    pub const DIGITS: &[u8] = b"semaphore e2ee v1 approval digits\0";
}

fn hash(parts: &[&[u8]]) -> Hash {
    let mut h = Sha256::new();
    for part in parts {
        h.update(part);
    }
    Hash(h.finalize().into())
}

/// The scope with its length in front, so it can't run into what follows.
fn framed(scope: &Scope) -> Vec<u8> {
    let bytes = scope.as_bytes();
    let mut out = (bytes.len() as u64).to_be_bytes().to_vec();
    out.extend_from_slice(bytes);
    out
}

pub fn device_id(key: &PublicKey) -> DeviceId {
    let mut id = [0; 16];
    id.copy_from_slice(&hash(&[label::DEVICE, &key.0]).0[..16]);
    id
}

/// The one accepted form of a key: canonically encoded, and in the prime-order subgroup.
fn parse_key(key: &PublicKey) -> Option<VerifyingKey> {
    let parsed = VerifyingKey::from_bytes(&key.0).ok()?;
    let point = parsed.to_edwards();
    (!parsed.is_weak() && point.is_torsion_free() && point.compress().to_bytes() == key.0)
        .then_some(parsed)
}

fn verify(key: &PublicKey, message: &[u8], signature: &[u8; 64]) -> bool {
    parse_key(key).is_some_and(|key| {
        key.verify_strict(message, &Signature::from_bytes(signature))
            .is_ok()
    })
}

/// A device's own key. Erased from memory when dropped.
pub struct DeviceKey(SigningKey);

impl DeviceKey {
    /// `seed` is 32 random bytes for a new device, or what [`DeviceKey::seed`] returned.
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(seed))
    }

    /// The secret, to seal and save.
    pub fn seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    pub fn public(&self) -> PublicKey {
        PublicKey(self.0.verifying_key().to_bytes())
    }

    pub fn id(&self) -> DeviceId {
        device_id(&self.public())
    }

    fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.0.sign(message).to_bytes()
    }
}

/// What the device logs say about a device and the key it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    Active {
        /// Whose log it is on. Take a member's owner only from here.
        owner: Scope,
    },
    /// Really that device's key, since taken off its log.
    Revoked { owner: Scope },
    /// Not in any log given. The copy may be old: fetch it again before refusing.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StandingError {
    /// One key is on the logs of two people, so it says nothing about whose device it is.
    #[error("one key is on the logs of two people")]
    TwoOwners,
    /// A log is not the one pinned: for example one of an identity given up.
    #[error(transparent)]
    Pin(#[from] PinError),
}

/// The standing of a device over the logs of everyone concerned, each with the pin the app holds
/// for that person **now**: take it from what is saved, not from when the log was opened.
pub fn standing<'a>(
    logs: impl IntoIterator<Item = (&'a DeviceLog, &'a Pinned)>,
    id: &DeviceId,
    key: &PublicKey,
) -> Result<Standing, StandingError> {
    let mut found = Standing::Unknown;
    for (log, pin) in logs {
        log.check(pin)?;
        let next = log.standing(id, key);
        found = match (found, next) {
            (found, Standing::Unknown) => found,
            (Standing::Unknown, next) => next,
            (
                Standing::Active { owner } | Standing::Revoked { owner },
                Standing::Active { owner: other } | Standing::Revoked { owner: other },
            ) if owner != other => return Err(StandingError::TwoOwners),
            // Two copies of one person's log: a removal is for good.
            (revoked @ Standing::Revoked { .. }, _) => revoked,
            (_, next) => next,
        };
    }
    Ok(found)
}
