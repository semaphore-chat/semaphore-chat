//! The part of end-to-end encryption where a mistake is a security bug: who a person's devices
//! are, and how a new one is approved. Pure: no network, clock, storage or logging. Random bytes
//! are passed in. Nothing in any app uses it yet.
//!
//! # What it promises
//!
//! - A [`DeviceLog`] only exists if every entry in it was signed by a device that was on the log
//!   at that point, every device on it proved that it holds its key, and it was made for this
//!   scope (server and user). A server can't write in it.
//! - Against a [`Pinned`] copy, a log that is shorter, different, or someone else's is refused.
//!   A new identity is reported, never taken over.
//! - The [`approval`] digits of two devices agree only if both saw the same keys, identity and
//!   log head, except with a chance of one in a million per attempt.
//!
//! # What it does not promise
//!
//! - The first time a log is seen there is nothing to compare it with. Only people comparing
//!   [`DeviceLog::identity_code`] closes that.
//! - A server can hold back new entries, so a removed device can look active for as long as it
//!   does. A pin only stops going back.
//! - It encrypts nothing.
//! - [`approval::Joiner::accept`] alone does not show that a person approved anything: see
//!   [`approval`].
//! - Our own code here has had no outside review.

pub mod approval;
mod log;

pub use log::{
    DeviceLog, LogError, MAX_ENTRIES, MAX_ENTRY_BYTES, MAX_LOG_BYTES, PinError, Pinned, Proof, Seen,
};

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// An Ed25519 public key.
pub type PublicKey = [u8; 32];
/// A SHA-256 hash.
pub type Hash = [u8; 32];
/// A device's name: the first 16 bytes of a hash of its key, so a new key is a new device.
pub type DeviceId = [u8; 16];

/// What a device signs or hashes starts with one of these. Each ends in a zero byte, so none is
/// the start of another. The `v1` covers the version of what follows.
mod label {
    pub const ENTRY: &[u8] = b"semaphore e2ee v1 log entry\0";
    pub const PROOF: &[u8] = b"semaphore e2ee v1 key proof\0";
    pub const IDENTITY: &[u8] = b"semaphore e2ee v1 identity\0";
    pub const DEVICE: &[u8] = b"semaphore e2ee v1 device id\0";
    pub const COMMITMENT: &[u8] = b"semaphore e2ee v1 approval commitment\0";
    pub const DIGITS: &[u8] = b"semaphore e2ee v1 approval digits\0";
}

fn hash(parts: &[&[u8]]) -> Hash {
    let mut h = Sha256::new();
    for part in parts {
        h.update(part);
    }
    h.finalize().into()
}

/// The scope with its length in front, so it can't run into what follows.
fn framed(scope: &[u8]) -> Vec<u8> {
    let mut out = (scope.len() as u64).to_be_bytes().to_vec();
    out.extend_from_slice(scope);
    out
}

pub fn device_id(key: &PublicKey) -> DeviceId {
    let mut id = [0; 16];
    id.copy_from_slice(&hash(&[label::DEVICE, key])[..16]);
    id
}

/// The one accepted form of a key: canonically encoded, and in the prime-order subgroup.
fn parse_key(key: &PublicKey) -> Option<VerifyingKey> {
    let parsed = VerifyingKey::from_bytes(key).ok()?;
    let point = parsed.to_edwards();
    (!parsed.is_weak() && point.is_torsion_free() && point.compress().to_bytes() == *key)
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
        self.0.verifying_key().to_bytes()
    }

    pub fn id(&self) -> DeviceId {
        device_id(&self.public())
    }

    fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.0.sign(message).to_bytes()
    }
}

/// What the device logs say about a device and the key it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Active,
    /// Really that device's key, since taken off its log.
    Revoked,
    /// Not in any log given. The copy may be old: fetch it again before refusing.
    Unknown,
}

/// The standing of a device over the logs of everyone concerned.
pub fn standing<'a>(
    logs: impl IntoIterator<Item = &'a DeviceLog>,
    id: &DeviceId,
    key: &PublicKey,
) -> Standing {
    let mut found = Standing::Unknown;
    for log in logs {
        match log.standing(id, key) {
            Standing::Active => return Standing::Active,
            Standing::Revoked => found = Standing::Revoked,
            Standing::Unknown => {}
        }
    }
    found
}
