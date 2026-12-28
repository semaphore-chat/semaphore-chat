//! How ids and bytes are written in JSON (2.0): UUIDs as lowercase text with dashes, bytes as
//! base64url without padding.

use crate::{ChatId, DeviceId, FileId, Hash, MessageId, SessionId, UserId};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use zeroize::Zeroizing;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// base64url without padding, as keys and hashes are written.
pub fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut group = [0; 4];
        group[1..1 + chunk.len()].copy_from_slice(chunk);
        let value = u32::from_be_bytes(group);
        for i in 0..=chunk.len() {
            out.push(ALPHABET[(value >> (18 - 6 * i)) as usize & 63] as char);
        }
    }
    out
}

/// Refuses padding, other characters, and leftover bits that are not zero.
pub fn from_base64url(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    if text.len() % 4 == 1 {
        return None;
    }
    let mut out = Zeroizing::new(Vec::with_capacity(text.len() / 4 * 3 + 2));
    let (mut value, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let six = ALPHABET.iter().position(|a| *a == c)?;
        value = (value << 6 | six as u32) & 0x00ff_ffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((value >> bits) as u8);
        }
    }
    (value & ((1 << bits) - 1) == 0).then_some(out)
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    let mut out = String::with_capacity(36);
    for (i, byte) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Only the usual lowercase form with dashes.
fn uuid_bytes(text: &str) -> Option<[u8; 16]> {
    let mut out = [0; 16];
    let digits: String = text.split('-').collect();
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(digits.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    (uuid_text(&out) == text).then_some(out)
}

macro_rules! uuid_serde {
    ($($name:ident),*) => {$(
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&uuid_text(&self.0))
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                uuid_bytes(&text).map(Self).ok_or_else(|| D::Error::custom("not an id"))
            }
        }
    )*};
}

uuid_serde!(ChatId, DeviceId, FileId, MessageId, SessionId, UserId);

impl Serialize for Hash {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64url(&self.0))
    }
}

impl<'de> Deserialize<'de> for Hash {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        from_base64url(&text)
            .and_then(|bytes| bytes.as_slice().try_into().ok())
            .map(Self)
            .ok_or_else(|| D::Error::custom("not a hash"))
    }
}
