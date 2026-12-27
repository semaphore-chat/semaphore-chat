//! The note a device that was scanned in sends with its sign-in (2.9):
//! `version 1 ‖ suite 1 ‖ sign key 32 ‖ seal key 32`, 66 bytes, 88 characters. Nothing signs it:
//! it is as good as the server's word. A note that is refused is ignored.

use crate::text::{base64url, from_base64url};
use crate::{ReadError, Reason, SealKey, SignKey};

const VERSION: u8 = 1;
const SUITE: u8 = 1;
const LEN: usize = 66;

/// The keys of the device to be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceNote {
    pub sign: SignKey,
    pub seal: SealKey,
}

impl DeviceNote {
    pub fn to_bytes(&self) -> [u8; LEN] {
        let mut out = [0; LEN];
        out[0] = VERSION;
        out[1] = SUITE;
        out[2..34].copy_from_slice(self.sign.as_bytes());
        out[34..].copy_from_slice(self.seal.as_bytes());
        out
    }

    /// As it goes into `deviceNote`.
    pub fn to_text(&self) -> String {
        base64url(&self.to_bytes())
    }

    pub fn read(bytes: &[u8]) -> Result<Self, ReadError> {
        let refuse = |step, reason| Err(ReadError::new(step, reason));
        match bytes.first() {
            None => return refuse(1, Reason::Size),
            Some(&VERSION) => {}
            Some(&other) => return refuse(1, Reason::Version(other)),
        }
        if bytes.len() != LEN {
            return refuse(1, Reason::Size);
        }
        if bytes[1] != SUITE {
            return refuse(1, Reason::Suite(bytes[1]));
        }
        let key = |at: usize| -> [u8; 32] { bytes[at..at + 32].try_into().expect("32 bytes") };
        let refused = |error| ReadError::new(2, Reason::PublicKey(error));
        Ok(Self {
            sign: SignKey::new(key(2)).map_err(refused)?,
            seal: SealKey::new(key(34)).map_err(refused)?,
        })
    }

    pub fn from_text(text: &str) -> Result<Self, ReadError> {
        let bytes = from_base64url(text).ok_or(ReadError::new(1, Reason::Encoding))?;
        Self::read(&bytes)
    }
}
