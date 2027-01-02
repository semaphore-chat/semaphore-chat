//! Common rules for the encrypted DM formats: keys, hashes and signatures (2.0 and 2.1). What an
//! app does with what it reads is in [`rules`].
//! Pure: no network, clock, storage or randomness. Random bytes and the time are passed in.
//!
//! Formats are read whole. A reader has three outcomes: good, too new (`UnknownVersion`: an
//! unknown version, suite or `v`), or damaged (everything else). Nothing is read from a format
//! before the checks it needs passed.
//!
//! Secret keys are wiped on drop and never printed by `Debug`, and neither is the content of a
//! message. A writer never takes a nonce, salt or one-time key from its caller: it takes a
//! [`Random`] source and draws each of them itself.

mod error;
mod file;
mod header;
mod json;
mod list;
mod message;
mod note;
mod record;
mod recovery;
pub mod rules;
mod scan;
mod seal;
mod session;
mod text;

pub use error::{ReadError, Reason, WriteError};
pub use file::{CHUNK_LEN, FileDecryptor, FileEncryptor, decrypt_file, encrypt_file, file_len};
pub use header::{Header, HeaderContext, HeaderOuter, Member, key_ref};

pub(crate) use list::verify_consent;
pub use list::{
    CompareError, Comparison, Head, Kind, List, ListError, Outcome, Role, Subject, compare,
    next_generation,
};
pub use message::{
    Body, Content, Expected, FileKey, FileRef, Opened, SealedKind, Span, Thumb, Unopened,
    read_message, seal_message,
};
pub use note::{Handover, NoteChat, NoteContext, NoteList, NotePerson, read_note, write_note};
pub use record::{
    Change, Record, RecordContext, RecordKind, Switch, write_record, write_record_after,
};
pub use recovery::RecoveryKey;
pub use scan::DeviceNote;
pub use seal::{SealSecret, open_outer, open_seal, seal_key, seal_outer};
pub use session::{check_session, session_body};
pub use text::{base64url, from_base64url};

use ed25519_dalek::VerifyingKey;
use sha2::{Digest, Sha256};
use std::fmt;
use zeroize::{Zeroize, Zeroizing};

/// The prefix of every label in `L(x)`.
const LABEL_PREFIX: &[u8] = b"semaphore e2ee v1 ";

/// Labels used in section 2. Each is used in one place only.
mod label {
    pub const DEVICE_ID: &[u8] = b"device id";
    pub const KEY_ID: &[u8] = b"key id";
    pub const IDENTITY: &[u8] = b"identity";
    pub const ENTRY_HASH: &[u8] = b"list entry hash";
    pub const ENTRY: &[u8] = b"list entry";
    pub const JOIN: &[u8] = b"join";
    pub const HEADER_HASH: &[u8] = b"header hash";
    pub const SENDING_KEY: &[u8] = b"sending key";
    pub const SEALED_KEY: &[u8] = b"sealed key";
    pub const MESSAGE: &[u8] = b"message";
    pub const MESSAGE_BODY: &[u8] = b"message body";
    pub const FILE: &[u8] = b"file";
    pub const RECORD_HASH: &[u8] = b"record hash";
    pub const CHAT_CHANGE: &[u8] = b"chat change";
    pub const HANDOVER: &[u8] = b"handover";
    pub const HANDOVER_BODY: &[u8] = b"handover body";
    pub const RECOVERY_CHECK: &[u8] = b"recovery check";
    pub const RECOVERY_SIGN: &[u8] = b"recovery sign";
    pub const RECOVERY_SEAL: &[u8] = b"recovery seal";
    pub const SESSION: &[u8] = b"session";
}

/// Where random bytes come from: the system generator (`getrandom`), passed in by the caller.
/// Every call must return fresh bytes. A writer draws each sending key, nonce, salt and one-time
/// key from it, so no caller ever holds one and can use it twice. A source that fails must panic.
pub trait Random {
    fn fill(&mut self, out: &mut [u8]);
}

impl<F: FnMut(&mut [u8])> Random for F {
    fn fill(&mut self, out: &mut [u8]) {
        self(out)
    }
}

pub(crate) fn drawn<const N: usize>(random: &mut dyn Random) -> Zeroizing<[u8; N]> {
    let mut out = Zeroizing::new([0; N]);
    random.fill(out.as_mut_slice());
    out
}

/// A user id: a UUID as its 16 raw bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UserId(pub [u8; 16]);

impl UserId {
    pub fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl From<[u8; 16]> for UserId {
    fn from(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }
}

/// A device id: the first 16 bytes of `H(device id; sign key)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeviceId(pub [u8; 16]);

impl DeviceId {
    pub fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl From<[u8; 16]> for DeviceId {
    fn from(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }
}

macro_rules! id16 {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub struct $name(pub [u8; 16]);

        impl $name {
            pub fn new(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            pub fn as_bytes(&self) -> &[u8; 16] {
                &self.0
            }
        }
    };
}

id16!(
    /// A chat's id: a UUID as its 16 raw bytes.
    ChatId
);
id16!(
    /// A message's id.
    MessageId
);
id16!(
    /// An uploaded file's id.
    FileId
);
id16!(
    /// A signed-in session's id.
    SessionId
);

/// A SHA-256 hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hash(pub [u8; 32]);

impl Hash {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Why a public key is refused by the rules of 2.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("sign key is not below the field prime")]
    SignKeyRange,
    #[error("sign key is a refused key")]
    SignKeyRefused,
    #[error("seal key is not below the field prime")]
    SealKeyRange,
    #[error("seal key has its top bit set")]
    SealKeyTopBit,
    #[error("seal key is a refused key")]
    SealKeyRefused,
}

/// Why checking a signature was refused, in the order of 2.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SignatureError {
    #[error("check 1, key: {0}")]
    Key(KeyError),
    #[error("check 2, first half: {0}")]
    FirstHalf(KeyError),
    #[error("check 3, last half is not below the group order")]
    LastHalf,
    #[error("check 4, signature did not verify")]
    Verify,
}

// The field prime p = 2^255 - 19, little-endian.
const FIELD_PRIME: [u8; 32] = [
    0xed, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
];

// The group order L = 2^252 + 27742317777372353535851937790883648493, little-endian.
const GROUP_ORDER: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10,
];

const REFUSED_SIGN_KEYS: [[u8; 32]; 10] = [
    [
        0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0,
    ],
    [
        0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0x80,
    ],
    [
        0xec, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0x7f,
    ],
    [
        0xec, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff,
    ],
    [
        0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0,
    ],
    [
        0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0x80,
    ],
    [
        0x26, 0xe8, 0x95, 0x8f, 0xc2, 0xb2, 0x27, 0xb0, 0x45, 0xc3, 0xf4, 0x89, 0xf2, 0xef, 0x98,
        0xf0, 0xd5, 0xdf, 0xac, 0x05, 0xd3, 0xc6, 0x33, 0x39, 0xb1, 0x38, 0x02, 0x88, 0x6d, 0x53,
        0xfc, 0x05,
    ],
    [
        0x26, 0xe8, 0x95, 0x8f, 0xc2, 0xb2, 0x27, 0xb0, 0x45, 0xc3, 0xf4, 0x89, 0xf2, 0xef, 0x98,
        0xf0, 0xd5, 0xdf, 0xac, 0x05, 0xd3, 0xc6, 0x33, 0x39, 0xb1, 0x38, 0x02, 0x88, 0x6d, 0x53,
        0xfc, 0x85,
    ],
    [
        0xc7, 0x17, 0x6a, 0x70, 0x3d, 0x4d, 0xd8, 0x4f, 0xba, 0x3c, 0x0b, 0x76, 0x0d, 0x10, 0x67,
        0x0f, 0x2a, 0x20, 0x53, 0xfa, 0x2c, 0x39, 0xcc, 0xc6, 0x4e, 0xc7, 0xfd, 0x77, 0x92, 0xac,
        0x03, 0x7a,
    ],
    [
        0xc7, 0x17, 0x6a, 0x70, 0x3d, 0x4d, 0xd8, 0x4f, 0xba, 0x3c, 0x0b, 0x76, 0x0d, 0x10, 0x67,
        0x0f, 0x2a, 0x20, 0x53, 0xfa, 0x2c, 0x39, 0xcc, 0xc6, 0x4e, 0xc7, 0xfd, 0x77, 0x92, 0xac,
        0x03, 0xfa,
    ],
];

const REFUSED_SEAL_KEYS: [[u8; 32]; 5] = [
    [
        0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0,
    ],
    [
        0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0,
    ],
    [
        0xec, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0x7f,
    ],
    [
        0xe0, 0xeb, 0x7a, 0x7c, 0x3b, 0x41, 0xb8, 0xae, 0x16, 0x56, 0xe3, 0xfa, 0xf1, 0x9f, 0xc4,
        0x6a, 0xda, 0x09, 0x8d, 0xeb, 0x9c, 0x32, 0xb1, 0xfd, 0x86, 0x62, 0x05, 0x16, 0x5f, 0x49,
        0xb8, 0x00,
    ],
    [
        0x5f, 0x9c, 0x95, 0xbc, 0xa3, 0x50, 0x8c, 0x24, 0xb1, 0xd0, 0xb1, 0x55, 0x9c, 0x83, 0xef,
        0x5b, 0x04, 0x44, 0x5c, 0xc4, 0x58, 0x1c, 0x8e, 0x86, 0xd8, 0x22, 0x4e, 0xdd, 0xd0, 0x9f,
        0x11, 0x57,
    ],
];

/// Whether the little-endian value with its top bit cleared is below the field prime.
fn below_field_prime(bytes: &[u8; 32]) -> bool {
    let mut value = *bytes;
    value[31] &= 0x7f;
    for (a, b) in value.iter().zip(FIELD_PRIME.iter()).rev() {
        if a != b {
            return a < b;
        }
    }
    false
}

/// The sign key rule of 2.1.
pub fn check_sign_key(key: &[u8; 32]) -> Result<(), KeyError> {
    if !below_field_prime(key) {
        return Err(KeyError::SignKeyRange);
    }
    if REFUSED_SIGN_KEYS.contains(key) {
        return Err(KeyError::SignKeyRefused);
    }
    Ok(())
}

/// The seal key rule of 2.1.
pub fn check_seal_key(key: &[u8; 32]) -> Result<(), KeyError> {
    if !below_field_prime(key) {
        return Err(KeyError::SealKeyRange);
    }
    if key[31] & 0x80 != 0 {
        return Err(KeyError::SealKeyTopBit);
    }
    if REFUSED_SEAL_KEYS.contains(key) {
        return Err(KeyError::SealKeyRefused);
    }
    Ok(())
}

/// Whether the little-endian signature scalar is below the group order.
fn scalar_in_range(scalar: &[u8; 32]) -> bool {
    for (a, b) in scalar.iter().zip(GROUP_ORDER.iter()).rev() {
        if a != b {
            return a < b;
        }
    }
    false
}

/// A validated sign public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SignKey([u8; 32]);

impl SignKey {
    pub fn new(bytes: [u8; 32]) -> Result<Self, KeyError> {
        check_sign_key(&bytes)?;
        Ok(Self(bytes))
    }

    pub(crate) fn from_validated(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// A validated seal public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SealKey([u8; 32]);

impl SealKey {
    pub fn new(bytes: [u8; 32]) -> Result<Self, KeyError> {
        check_seal_key(&bytes)?;
        Ok(Self(bytes))
    }

    pub(crate) fn from_validated(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

fn labeled(label: &[u8], message: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(LABEL_PREFIX.len() + label.len() + 1 + message.len());
    out.extend_from_slice(LABEL_PREFIX);
    out.extend_from_slice(label);
    out.push(0);
    out.extend_from_slice(message);
    out
}

/// `H(x; a ‖ b)` of 2.0.
pub(crate) fn hash(label: &[u8], message: &[u8]) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update(LABEL_PREFIX);
    hasher.update(label);
    hasher.update([0]);
    hasher.update(message);
    Hash(hasher.finalize().into())
}

/// Check a signature in the order of 2.1: the key, the first half, the last half, then the
/// library's own check. The signed message is `L(label) ‖ message`.
pub(crate) fn verify(
    key: &[u8; 32],
    label: &[u8],
    message: &[u8],
    signature: &[u8; 64],
) -> Result<(), SignatureError> {
    check_sign_key(key).map_err(SignatureError::Key)?;
    let first_half: [u8; 32] = signature[..32].try_into().expect("first half is 32 bytes");
    check_sign_key(&first_half).map_err(SignatureError::FirstHalf)?;
    let last_half: [u8; 32] = signature[32..].try_into().expect("last half is 32 bytes");
    if !scalar_in_range(&last_half) {
        return Err(SignatureError::LastHalf);
    }
    let verifying = VerifyingKey::from_bytes(key).map_err(|_| SignatureError::Verify)?;
    let signed = labeled(label, message);
    verifying
        .verify_strict(&signed, &ed25519_dalek::Signature::from_bytes(signature))
        .map_err(|_| SignatureError::Verify)
}

/// A device's Ed25519 signing key. The seed is wiped on drop and never printed.
pub struct SigningKey {
    seed: [u8; 32],
}

impl SigningKey {
    /// `seed` is 32 random bytes for a new device, or what [`SigningKey::seed`] returned.
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self { seed: *seed }
    }

    /// The secret, to seal and save. Wiped when dropped.
    pub fn seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.seed)
    }

    pub fn public(&self) -> SignKey {
        let key = ed25519_dalek::SigningKey::from_bytes(&self.seed);
        SignKey::from_validated(key.verifying_key().to_bytes())
    }

    pub fn id(&self) -> DeviceId {
        device_id(&self.public())
    }

    pub(crate) fn sign_labeled(&self, label: &[u8], message: &[u8]) -> [u8; 64] {
        use ed25519_dalek::Signer;
        let key = ed25519_dalek::SigningKey::from_bytes(&self.seed);
        key.sign(&labeled(label, message)).to_bytes()
    }
}

impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SigningKey(..)")
    }
}

impl Drop for SigningKey {
    fn drop(&mut self) {
        self.seed.zeroize();
    }
}

/// A sending key: 32 random bytes for AES-256-GCM. Wiped on drop and never printed.
pub struct SendingKey {
    bytes: [u8; 32],
}

impl SendingKey {
    pub(crate) fn new(bytes: &[u8; 32]) -> Self {
        Self { bytes: *bytes }
    }

    /// A key of chosen bytes, for tests. An app makes one only with [`Header::create`] and gets
    /// one back only from [`open_seal`].
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn for_tests(bytes: &[u8; 32]) -> Self {
        Self::new(bytes)
    }

    /// `H(key id; sending key)`.
    pub fn key_id(&self) -> Hash {
        hash(label::KEY_ID, &self.bytes)
    }
}

impl fmt::Debug for SendingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SendingKey(..)")
    }
}

impl Drop for SendingKey {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

/// The first 16 bytes of `H(device id; sign key)`.
pub fn device_id(key: &SignKey) -> DeviceId {
    let digest = hash(label::DEVICE_ID, key.as_bytes());
    DeviceId(digest.0[..16].try_into().expect("first 16 bytes"))
}

#[cfg(test)]
mod tests;
