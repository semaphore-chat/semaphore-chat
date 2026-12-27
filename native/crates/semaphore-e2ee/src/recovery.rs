//! The recovery key (2.10): 16 random bytes `r`, shown as `r ‖ check` in Crockford base32, and the
//! two private keys made from it.

use crate::{
    Random, ReadError, Reason, SealSecret, SigningKey, UserId, drawn, hash, label, labeled,
};
use sha2::Sha256;
use std::fmt;
use zeroize::{Zeroize, Zeroizing};

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CHARACTERS: usize = 32;
const LEN: usize = 20;

/// Wiped on drop and never printed by `Debug`.
pub struct RecoveryKey {
    r: [u8; 16],
}

impl fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryKey(..)")
    }
}

impl Drop for RecoveryKey {
    fn drop(&mut self) {
        self.r.zeroize();
    }
}

/// `r ‖ check`.
fn with_check(r: &[u8; 16]) -> Zeroizing<[u8; LEN]> {
    let mut out = Zeroizing::new([0; LEN]);
    out[..16].copy_from_slice(r);
    out[16..].copy_from_slice(&hash(label::RECOVERY_CHECK, r).0[..4]);
    out
}

impl RecoveryKey {
    pub fn new(random: &mut dyn Random) -> Self {
        Self { r: *drawn(random) }
    }

    /// What people see: 8 groups of 4, with dashes.
    pub fn shown(&self) -> Zeroizing<String> {
        let bytes = with_check(&self.r);
        let mut out = Zeroizing::new(String::with_capacity(CHARACTERS + CHARACTERS / 4));
        let (mut value, mut bits, mut written) = (0u32, 0, 0);
        for byte in bytes.iter() {
            value = (value << 8 | u32::from(*byte)) & 0x1fff;
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                if written > 0 && written % 4 == 0 {
                    out.push('-');
                }
                out.push(ALPHABET[(value >> bits) as usize & 31] as char);
                written += 1;
            }
        }
        out
    }

    /// Read what a person typed: spaces and dashes are ignored, any case, `O` is 0, `I` and `L`
    /// are 1. Step 1: 32 characters of the alphabet. Step 2: the check fits.
    pub fn read(typed: &str) -> Result<Self, ReadError> {
        let wrong = ReadError::new(1, Reason::RecoveryCheck);
        let mut bytes = Zeroizing::new([0; LEN]);
        let (mut value, mut bits, mut read, mut at) = (0u32, 0, 0, 0);
        for c in typed.chars().filter(|c| !matches!(c, ' ' | '-')) {
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };
            let five = ALPHABET
                .iter()
                .position(|a| char::from(*a) == c)
                .ok_or(wrong)?;
            read += 1;
            if read > CHARACTERS {
                return Err(wrong);
            }
            value = (value << 5 | five as u32) & 0x1fff;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                bytes[at] = (value >> bits) as u8;
                at += 1;
            }
        }
        if read != CHARACTERS {
            return Err(wrong);
        }
        let key = Self {
            r: bytes[..16].try_into().expect("16 bytes"),
        };
        if with_check(&key.r)[16..] != bytes[16..] {
            return Err(ReadError::new(2, Reason::RecoveryCheck));
        }
        Ok(key)
    }

    fn derive(&self, name: &[u8], user: UserId) -> Zeroizing<[u8; 32]> {
        let mut out = Zeroizing::new([0; 32]);
        hkdf::Hkdf::<Sha256>::new(None, &self.r)
            .expand(&labeled(name, &user.0), out.as_mut_slice())
            .expect("32 bytes of output");
        out
    }

    /// The recovery key's sign key for this user; its device id is made like any other.
    pub fn signing_key(&self, user: UserId) -> SigningKey {
        SigningKey::from_seed(&self.derive(label::RECOVERY_SIGN, user))
    }

    pub fn seal_secret(&self, user: UserId) -> SealSecret {
        SealSecret::from_bytes(&self.derive(label::RECOVERY_SEAL, user))
    }
}
