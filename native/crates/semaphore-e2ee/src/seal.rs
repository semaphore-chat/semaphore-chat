//! A sending key sealed to one device (2.4): `suite 1 ‖ enc 32 ‖ ciphertext 48`, 81 bytes.
//!
//! Suite 1 is HPKE (RFC 9180) base mode, one shot: DHKEM(X25519, HKDF-SHA256), HKDF-SHA256,
//! AES-256-GCM.

use crate::{
    DeviceId, Header, HeaderOuter, List, Random, ReadError, Reason, SealKey, SendingKey,
    WriteError, check_seal_key, device_id, label, labeled,
};
use hpke::{
    Deserializable, Kem, OpModeR, OpModeS, Serializable, aead::AesGcm256, kdf::HkdfSha256,
    kem::X25519HkdfSha256, rand_core,
};
use std::convert::Infallible;
use std::fmt;
use zeroize::{Zeroize, Zeroizing};

const SUITE: u8 = 1;
const SEALED_LEN: usize = 81;

/// A device's X25519 private key (or the recovery key's). Wiped on drop and never printed.
pub struct SealSecret {
    bytes: [u8; 32],
}

impl SealSecret {
    /// `bytes` is 32 random bytes for a new device, or what [`SealSecret::secret`] returned.
    pub fn from_bytes(bytes: &[u8; 32]) -> Self {
        Self { bytes: *bytes }
    }

    /// The secret, to seal and save. Wiped when dropped.
    pub fn secret(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.bytes)
    }

    fn private(&self) -> <X25519HkdfSha256 as Kem>::PrivateKey {
        <X25519HkdfSha256 as Kem>::PrivateKey::from_bytes(&self.bytes).expect("32 bytes")
    }

    pub fn public(&self) -> SealKey {
        let public = X25519HkdfSha256::sk_to_pk(&self.private()).to_bytes();
        SealKey::from_validated(public.as_slice().try_into().expect("32 bytes"))
    }
}

impl fmt::Debug for SealSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SealSecret(..)")
    }
}

impl Drop for SealSecret {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

/// [`Random`] as the generator HPKE draws its one-time key from.
struct Source<'a>(&'a mut dyn Random);

impl rand_core::TryRng for Source<'_> {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        let mut out = [0; 4];
        self.0.fill(&mut out);
        Ok(u32::from_le_bytes(out))
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        let mut out = [0; 8];
        self.0.fill(&mut out);
        Ok(u64::from_le_bytes(out))
    }

    fn try_fill_bytes(&mut self, out: &mut [u8]) -> Result<(), Infallible> {
        self.0.fill(out);
        Ok(())
    }
}

impl rand_core::TryCryptoRng for Source<'_> {}

/// `enc ‖ ciphertext` for one message to `to`, with `info` = `L(name)`.
pub(crate) fn hpke_seal(
    random: &mut dyn Random,
    to: &SealKey,
    name: &[u8],
    aad: &[u8],
    content: &[u8],
) -> Vec<u8> {
    let public = <X25519HkdfSha256 as Kem>::PublicKey::from_bytes(to.as_bytes()).expect("32 bytes");
    // Fails only for a key of low order, which `SealKey` refuses, or content far over any format.
    let (enc, ciphertext) =
        hpke::single_shot_seal_with_rng::<AesGcm256, HkdfSha256, X25519HkdfSha256>(
            &OpModeS::Base,
            &public,
            &labeled(name, &[]),
            content,
            aad,
            &mut Source(random),
        )
        .expect("a checked seal key and short content");
    let mut out = enc.to_bytes().to_vec();
    out.extend_from_slice(&ciphertext);
    out
}

/// Open `enc ‖ ciphertext`. `enc` must pass the seal key rule of 2.1 first: that is reader step
/// `step`, and opening is the next one.
pub(crate) fn hpke_open(
    step: u8,
    secret: &SealSecret,
    enc: &[u8; 32],
    name: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, ReadError> {
    check_seal_key(enc).map_err(|error| ReadError::new(step, Reason::Enc(error)))?;
    let enc = <X25519HkdfSha256 as Kem>::EncappedKey::from_bytes(enc).expect("32 bytes");
    hpke::single_shot_open::<AesGcm256, HkdfSha256, X25519HkdfSha256>(
        &OpModeR::Base,
        &secret.private(),
        &enc,
        &labeled(name, &[]),
        ciphertext,
        aad,
    )
    .map(Zeroizing::new)
    .map_err(|_| ReadError::new(step + 1, Reason::Open))
}

fn aad(header: &HeaderOuter, device: DeviceId) -> Vec<u8> {
    [header.key_ref().0.as_slice(), &device.0].concat()
}

/// Seal the sending key of `header` to a device that is active on `list`, the list of one of the
/// header's members. The seal key is the one the list names. Draws a new one-time key every time.
pub fn seal_key(
    random: &mut dyn Random,
    header: &Header,
    key: &SendingKey,
    list: &List,
    device: DeviceId,
) -> Result<[u8; SEALED_LEN], WriteError> {
    seal_outer(random, header.outer(), key, list, device)
}

/// [`seal_key`] for a header read with [`Header::read_outer`]: to pass a key that was opened on to
/// another device. It vouches for nothing about who wrote a message under that key.
pub fn seal_outer(
    random: &mut dyn Random,
    header: &HeaderOuter,
    key: &SendingKey,
    list: &List,
    device: DeviceId,
) -> Result<[u8; SEALED_LEN], WriteError> {
    if key.key_id() != header.key_id() {
        return Err(WriteError::WrongKey);
    }
    if !header.members().iter().any(|m| m.user == list.user()) {
        return Err(WriteError::NotAMember);
    }
    let to = list
        .active()
        .iter()
        .find(|subject| device_id(&subject.sign) == device)
        .ok_or(WriteError::NotActive)?;
    let sealed = hpke_seal(
        random,
        &to.seal,
        label::SEALED_KEY,
        &aad(header, device),
        &key.bytes,
    );
    let mut out = [SUITE; SEALED_LEN];
    out[1..].copy_from_slice(&sealed);
    Ok(out)
}

/// Open the sending key sealed to `device`. Anything refused here is a bad seal (3.7), unless its
/// outcome is too new.
pub fn open_seal(
    sealed: &[u8],
    header: &Header,
    device: DeviceId,
    secret: &SealSecret,
) -> Result<SendingKey, ReadError> {
    open_outer(sealed, header.outer(), device, secret)
}

/// [`open_seal`] for a header read with [`Header::read_outer`]. The key it gives is the one the
/// header names; nothing says who wrote the header or any message under the key.
pub fn open_outer(
    sealed: &[u8],
    header: &HeaderOuter,
    device: DeviceId,
    secret: &SealSecret,
) -> Result<SendingKey, ReadError> {
    let refuse = |reason| Err(ReadError::new(1, reason));
    match sealed.first() {
        None => return refuse(Reason::Size),
        Some(&SUITE) => {}
        Some(&other) => return refuse(Reason::Suite(other)),
    }
    if sealed.len() != SEALED_LEN {
        return refuse(Reason::Size);
    }
    let content = hpke_open(
        2,
        secret,
        sealed[1..33].try_into().expect("32 bytes"),
        label::SEALED_KEY,
        &aad(header, device),
        &sealed[33..],
    )?;
    let Ok(bytes) = <&[u8; 32]>::try_from(content.as_slice()) else {
        return Err(ReadError::new(4, Reason::Size));
    };
    let key = SendingKey::new(bytes);
    if key.key_id() != header.key_id() {
        return Err(ReadError::new(4, Reason::KeyId));
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hpke::aead::AesGcm128;

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    /// RFC 9180 A.1.1: base mode with the KEM and KDF of suite 1. The RFC prints no example with
    /// this KEM and AES-256-GCM, so the AEAD here is AES-128-GCM; suite 1 as a whole is held to
    /// the vectors Python makes. The one-time key comes from [`Source`], as when we seal.
    #[test]
    fn rfc_9180_example() {
        let mut ikm = unhex("7268600d403fce431561aef583ee1613527cff655c1343f29812e66706df3234");
        let mut random = |out: &mut [u8]| {
            out.copy_from_slice(&ikm);
            ikm.clear();
        };
        let public = <X25519HkdfSha256 as Kem>::PublicKey::from_bytes(&unhex(
            "3948cfe0ad1ddb695d780e59077195da6c56506b027329794ab02bca80815c4d",
        ))
        .unwrap();
        let (enc, sealed) =
            hpke::single_shot_seal_with_rng::<AesGcm128, HkdfSha256, X25519HkdfSha256>(
                &OpModeS::Base,
                &public,
                &unhex("4f6465206f6e2061204772656369616e2055726e"),
                &unhex("4265617574792069732074727574682c20747275746820626561757479"),
                &unhex("436f756e742d30"),
                &mut Source(&mut random),
            )
            .unwrap();
        assert_eq!(
            enc.to_bytes().to_vec(),
            unhex("37fda3567bdbd628e88668c3c8d7e97d1d1253b6d4ea6d44c150f741f1bf4431")
        );
        assert_eq!(
            sealed,
            unhex(
                "f938558b5d72f1a23810b4be2ab4f84331acc02fc97babc53a52ae8218a355a96d8770ac83d07bea87e13c512a"
            )
        );
    }
}
