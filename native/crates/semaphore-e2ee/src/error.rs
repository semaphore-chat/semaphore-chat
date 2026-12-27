//! Why a format is refused when read, and why one is not written. Neither ever holds content.

use crate::{KeyError, Outcome, SignatureError, UserId};

/// A refused format: the reader step that refused it, and why. A refused input changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("reader step {step}: {reason}")]
pub struct ReadError {
    pub step: u8,
    pub reason: Reason,
}

impl ReadError {
    pub(crate) fn new(step: u8, reason: Reason) -> Self {
        Self { step, reason }
    }

    /// Too new for an unknown version, suite, kind or `v` and for a reserved place, waiting for a
    /// missing device list, and damaged for everything else.
    pub fn outcome(&self) -> Outcome {
        match self.reason {
            Reason::Version(_)
            | Reason::Suite(_)
            | Reason::Kind(_)
            | Reason::BodyVersion
            | Reason::ReservedPlace(_) => Outcome::TooNew,
            Reason::ListUnknown(_) | Reason::DeviceUnknown(_) => Outcome::Waiting,
            _ => Outcome::Damaged,
        }
    }
}

/// What a reader found wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Reason {
    #[error("wrong size")]
    Size,
    #[error("unknown version {0}")]
    Version(u8),
    #[error("unknown suite {0}")]
    Suite(u8),
    #[error("unknown kind {0}")]
    Kind(u8),
    #[error("unknown body version")]
    BodyVersion,
    #[error("place {0} is not built yet")]
    ReservedPlace(u8),
    #[error("no such place: {0}")]
    Place(u8),
    #[error("extension is over the limit")]
    Extension,
    #[error("members are wrong")]
    Members,
    #[error("record number is zero")]
    RecordNumber,
    #[error("not the header that was asked for")]
    KeyRef,
    #[error("another chat")]
    Chat,
    #[error("the writer is not a member")]
    Writer,
    #[error("the named head is on no accepted list of this user")]
    ListUnknown(UserId),
    #[error("the signing device is on no accepted list of this user")]
    DeviceUnknown(UserId),
    #[error("the device was not an active app device, or has another role")]
    Device,
    #[error("signature: {0}")]
    Signature(SignatureError),
    #[error("not the kind expected here")]
    WrongKind,
    #[error("message id or revision differs from the row")]
    Row,
    #[error("author differs")]
    Author,
    #[error("does not fit its header")]
    Header,
    #[error("one-time key: {0}")]
    Enc(KeyError),
    #[error("does not open")]
    Open,
    #[error("not the key the header names")]
    KeyId,
    #[error("content length or padding is wrong")]
    Padding,
    #[error("content is not the JSON it should be")]
    Json,
    #[error("content is over a limit")]
    Limits,
    #[error("the file is not the size it should be, or a chunk is missing or extra")]
    Chunks,
    #[error("the file is not the one the message names")]
    FileHash,
    #[error("the number or the hash does not follow the record before")]
    Chain,
    #[error("for another user or device")]
    Receiver,
    #[error("not this device's own add entry")]
    AddEntry,
    #[error("not the device that added this one")]
    SigningDevice,
    #[error("not base64url")]
    Encoding,
    #[error("key: {0}")]
    PublicKey(KeyError),
    #[error("that is not a recovery key")]
    RecoveryCheck,
}

/// Why something was not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("this key is not the writer named there")]
    NotTheWriter,
    #[error("not the sending key of this header")]
    WrongKey,
    #[error("this message is too long for an encrypted chat")]
    TooLong,
    #[error("content is over a limit")]
    Limits,
    #[error("a new message needs a random (version 4) id")]
    MessageId,
    #[error("extension is over the limit")]
    Extension,
    #[error("members are wrong")]
    Members,
    #[error("record number is out of range")]
    RecordNumber,
    #[error("the record before is of another chat")]
    Chat,
    #[error("a chunk of this length does not belong here")]
    Chunk,
    #[error("that device was not added to this list by this key")]
    NotAdded,
    #[error("that list is not a member's")]
    NotAMember,
    #[error("that device is not active on this list")]
    NotActive,
}
