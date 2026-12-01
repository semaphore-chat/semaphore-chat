//! Push notifications (D8): the subscriptions a device registers, and a real `aes128gcm`
//! (RFC 8291) Web Push message for one of them.
//!
//! A device test needs bytes a real UnifiedPush connector would accept. The fake encrypts a
//! payload shaped like the backend's to the subscription it stored, and the test decrypts it with
//! the subscription's private key, or hands the bytes to the connector.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::SecureRandom as _;
use ring::{aead, agreement, hmac, rand};

/// The backend's `rs`: the record size the body advertises (RFC 8188). One short last record is
/// allowed, so the payload is not padded to it.
pub const RECORD_SIZE: u32 = 4096;
/// RFC 8291's `auth_info` prefix, including its NUL.
const AUTH_INFO: &[u8] = b"WebPush: info\0";
const CEK_INFO: &[u8] = b"Content-Encoding: aes128gcm\0";
const NONCE_INFO: &[u8] = b"Content-Encoding: nonce\0";
/// The last (here: only) record's padding delimiter.
const LAST_RECORD: u8 = 0x02;
/// An uncompressed P-256 point.
const P256_PUBLIC_KEY: usize = 65;
/// The length RFC 8291's `auth_secret` is.
const AUTH_SECRET: usize = 16;

/// One Web Push subscription, as `POST /api/push/subscribe` carries it.
#[derive(Clone, Debug)]
pub struct Subscription {
    pub user_id: String,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    /// Stored as the backend does (its subscriptions list shows it); nothing here reads it.
    #[allow(dead_code)]
    pub user_agent: Option<String>,
}

/// One encrypted message the control built, kept so a later device test can deliver it without
/// calling the control again: `FakeServer::push_messages` reads these, and the control returns
/// the same bytes over HTTP.
#[derive(Clone, Debug)]
pub struct Message {
    pub id: String,
    pub endpoint: String,
    /// The JSON before encryption.
    pub plaintext: Vec<u8>,
    /// The RFC 8291 `aes128gcm` body.
    pub body: Vec<u8>,
}

pub struct Push {
    /// A valid P-256 public key, so a client sees the shape of the real route. Its private half
    /// is discarded: the fake never signs a VAPID JWT.
    pub vapid_public_key: String,
    pub subscriptions: Vec<Subscription>,
    pub messages: Vec<Message>,
    /// The DM call decline tokens the `push_dm_call` control handed out: token, then the DM group
    /// and the user it declines for (`POST /api/voice-presence/push/decline`).
    pub decline_tokens: Vec<(String, String, String)>,
    /// Every decline that came by token, in order: (DM group, user).
    pub token_declines: Vec<(String, String)>,
}

impl Push {
    pub fn new() -> Self {
        let rng = rand::SystemRandom::new();
        let key = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)
            .expect("the system random source works");
        let public = key
            .compute_public_key()
            .expect("a generated P-256 key has a public key");
        Self {
            vapid_public_key: URL_SAFE_NO_PAD.encode(public.as_ref()),
            subscriptions: Vec::new(),
            messages: Vec::new(),
            decline_tokens: Vec::new(),
            token_declines: Vec::new(),
        }
    }

    /// The backend upserts on `(userId, endpoint)`.
    /// A fresh decline token for `user_id` in `dm_group_id`'s call, as a ring push carries.
    pub fn issue_decline_token(&mut self, dm_group_id: &str, user_id: &str) -> String {
        let token = format!("fake-decline-{}", self.decline_tokens.len() + 1);
        self.decline_tokens
            .push((token.clone(), dm_group_id.to_owned(), user_id.to_owned()));
        token
    }

    pub fn subscribe(&mut self, subscription: Subscription) {
        self.subscriptions.retain(|stored| {
            stored.user_id != subscription.user_id || stored.endpoint != subscription.endpoint
        });
        self.subscriptions.push(subscription);
    }

    pub fn unsubscribe(&mut self, user_id: &str, endpoint: &str) {
        self.subscriptions
            .retain(|stored| stored.user_id != user_id || stored.endpoint != endpoint);
    }

    /// The user's named subscription, or else the one registered last.
    pub fn subscription(&self, user_id: &str, endpoint: Option<&str>) -> Option<&Subscription> {
        match endpoint {
            Some(endpoint) => self
                .subscriptions
                .iter()
                .find(|stored| stored.user_id == user_id && stored.endpoint == endpoint),
            None => self
                .subscriptions
                .iter()
                .rev()
                .find(|stored| stored.user_id == user_id),
        }
    }
}

/// Decodes a Web Push key, which is base64url without padding (a padded value is accepted too).
pub fn decode_key(value: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD
        .decode(value)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(value))
        .map_err(|_| "not base64url".to_owned())
}

/// The RFC 8291 `aes128gcm` body for `plaintext`, readable only with the subscription's private
/// key: `salt | rs | idlen | as_public | ciphertext`.
pub fn encrypt(ua_public: &[u8], auth_secret: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let rng = rand::SystemRandom::new();
    let ephemeral = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)
        .map_err(|_| "cannot generate the ephemeral key")?;
    let as_public = ephemeral
        .compute_public_key()
        .map_err(|_| "cannot derive the ephemeral public key")?
        .as_ref()
        .to_vec();
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, ua_public);
    let ecdh_secret = agreement::agree_ephemeral(ephemeral, &peer, |secret| secret.to_vec())
        .map_err(|_| "p256dh is not a P-256 point")?;
    let mut salt = [0u8; 16];
    rng.fill(&mut salt)
        .map_err(|_| "cannot read the system random source")?;
    encrypt_with(
        &ecdh_secret,
        ua_public,
        &as_public,
        auth_secret,
        &salt,
        plaintext,
    )
}

/// The same body for caller-chosen inputs: the ECDH secret, the sender's public key and the salt.
/// RFC 8291 Appendix A lists all of these, so a test can reproduce the RFC's example exactly.
fn encrypt_with(
    ecdh_secret: &[u8],
    ua_public: &[u8],
    as_public: &[u8],
    auth_secret: &[u8],
    salt: &[u8; 16],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    if ua_public.len() != P256_PUBLIC_KEY || ua_public.first() != Some(&0x04) {
        return Err("p256dh is not an uncompressed P-256 key".into());
    }
    if as_public.len() != P256_PUBLIC_KEY || as_public.first() != Some(&0x04) {
        return Err("as_public is not an uncompressed P-256 key".into());
    }
    if auth_secret.len() != AUTH_SECRET {
        return Err("auth is not 16 bytes".into());
    }
    if ecdh_secret.len() != 32 {
        return Err("the ECDH secret is not 32 bytes".into());
    }
    if plaintext.len() + 17 > RECORD_SIZE as usize {
        return Err("the payload does not fit one 4096-byte record".into());
    }

    // RFC 8291: the key and nonce come from the auth secret and both public keys, then the salt.
    let mut auth_info = Vec::with_capacity(AUTH_INFO.len() + 2 * P256_PUBLIC_KEY);
    auth_info.extend_from_slice(AUTH_INFO);
    auth_info.extend_from_slice(ua_public);
    auth_info.extend_from_slice(as_public);
    let prk_key = hkdf_extract(auth_secret, ecdh_secret);
    let ikm = hkdf_expand(&prk_key, &auth_info, 32);
    let prk = hkdf_extract(salt, &ikm);
    let cek = hkdf_expand(&prk, CEK_INFO, 16);
    let nonce = hkdf_expand(&prk, NONCE_INFO, 12);

    let unbound =
        aead::UnboundKey::new(&aead::AES_128_GCM, &cek).map_err(|_| "cannot make the AES key")?;
    let key = aead::LessSafeKey::new(unbound);
    let nonce: [u8; 12] = nonce
        .as_slice()
        .try_into()
        .map_err(|_| "cannot make the nonce")?;
    let mut record = plaintext.to_vec();
    record.push(LAST_RECORD);
    key.seal_in_place_append_tag(
        aead::Nonce::assume_unique_for_key(nonce),
        aead::Aad::empty(),
        &mut record,
    )
    .map_err(|_| "cannot encrypt the payload")?;

    let mut body = Vec::with_capacity(16 + 4 + 1 + P256_PUBLIC_KEY + record.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(as_public.len() as u8);
    body.extend_from_slice(as_public);
    body.extend_from_slice(&record);
    Ok(body)
}

/// RFC 5869 `HKDF-Extract` with SHA-256 (ring has no HKDF module).
fn hkdf_extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, salt);
    let tag = hmac::sign(&key, ikm);
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

/// RFC 5869 `HKDF-Expand` with SHA-256.
fn hkdf_expand(prk: &[u8], info: &[u8], length: usize) -> Vec<u8> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, prk);
    let mut out = Vec::with_capacity(length);
    let mut previous: Vec<u8> = Vec::new();
    let mut counter = 1u8;
    while out.len() < length {
        let mut input = previous;
        input.extend_from_slice(info);
        input.push(counter);
        previous = hmac::sign(&key, &input).as_ref().to_vec();
        let take = (length - out.len()).min(previous.len());
        out.extend_from_slice(&previous[..take]);
        counter = counter.wrapping_add(1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 5869 `HKDF-Extract`, written out again so the decrypt below does not lean on the
    /// encrypt's helpers.
    fn extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
        let key = hmac::Key::new(hmac::HMAC_SHA256, salt);
        let mut out = [0u8; 32];
        out.copy_from_slice(hmac::sign(&key, ikm).as_ref());
        out
    }

    /// RFC 5869 `HKDF-Expand`.
    fn expand(prk: &[u8], info: &[u8], length: usize) -> Vec<u8> {
        let key = hmac::Key::new(hmac::HMAC_SHA256, prk);
        let mut out = Vec::with_capacity(length);
        let mut previous: Vec<u8> = Vec::new();
        let mut counter = 1u8;
        while out.len() < length {
            let mut input = previous;
            input.extend_from_slice(info);
            input.push(counter);
            previous = hmac::sign(&key, &input).as_ref().to_vec();
            let take = (length - out.len()).min(previous.len());
            out.extend_from_slice(&previous[..take]);
            counter = counter.wrapping_add(1);
        }
        out
    }

    /// The ECDH secret the subscription's private key and the sender's public key agree on.
    /// `as_public` is the keyid inside the RFC 8291 body.
    fn agree(ua_private: agreement::EphemeralPrivateKey, body: &[u8]) -> Vec<u8> {
        assert!(body.len() > 21 + P256_PUBLIC_KEY + 16, "a truncated body");
        let idlen = body[20] as usize;
        assert_eq!(
            idlen, P256_PUBLIC_KEY,
            "the keyid is the sender's public key"
        );
        let as_public = &body[21..21 + idlen];
        let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, as_public);
        agreement::agree_ephemeral(ua_private, &peer, |secret| secret.to_vec())
            .expect("the sender's public key is a P-256 point")
    }

    /// RFC 8291 section 3.4 and RFC 8188 section 2: what a push service delivers, opened with the
    /// subscription's private key. `salt | rs | idlen | as_public | ciphertext`, where the
    /// ciphertext is one last record ending in the `0x02` padding delimiter. `None` when it does
    /// not authenticate.
    fn decrypt(
        ecdh_secret: &[u8],
        ua_public: &[u8],
        auth_secret: &[u8],
        body: &[u8],
    ) -> Option<Vec<u8>> {
        assert!(body.len() > 21 + P256_PUBLIC_KEY + 16, "a truncated body");
        let salt = &body[..16];
        let rs = u32::from_be_bytes(body[16..20].try_into().ok()?);
        assert_eq!(rs, RECORD_SIZE, "rs is the backend's 4096");
        let idlen = body[20] as usize;
        assert_eq!(
            idlen, P256_PUBLIC_KEY,
            "the keyid is the sender's public key"
        );
        let as_public = &body[21..21 + idlen];
        assert_eq!(as_public[0], 0x04, "an uncompressed P-256 point");
        let ciphertext = &body[21 + idlen..];

        let mut auth_info = AUTH_INFO.to_vec();
        auth_info.extend_from_slice(ua_public);
        auth_info.extend_from_slice(as_public);
        let prk_key = extract(auth_secret, ecdh_secret);
        let ikm = expand(&prk_key, &auth_info, 32);
        let prk = extract(salt, &ikm);
        let cek = expand(&prk, CEK_INFO, 16);
        let nonce = expand(&prk, NONCE_INFO, 12);

        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).ok()?);
        let nonce: [u8; 12] = nonce.try_into().ok()?;
        let mut record = ciphertext.to_vec();
        let opened = key
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::empty(),
                &mut record,
            )
            .ok()?;
        if opened.last() != Some(&LAST_RECORD) {
            return None;
        }
        Some(opened[..opened.len() - 1].to_vec())
    }

    fn subscription() -> (agreement::EphemeralPrivateKey, Vec<u8>, Vec<u8>) {
        let rng = rand::SystemRandom::new();
        let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)
            .expect("a P-256 key");
        let public = private
            .compute_public_key()
            .expect("a generated key has a public key")
            .as_ref()
            .to_vec();
        let mut auth = vec![0u8; AUTH_SECRET];
        rng.fill(&mut auth).expect("the system random source works");
        (private, public, auth)
    }

    #[test]
    fn a_payload_encrypts_to_a_body_its_subscription_can_decrypt() {
        let (private, public, auth) = subscription();
        let plaintext = br#"{"title":"Ada","body":"the message"}"#;
        let body = encrypt(&public, &auth, plaintext).expect("a valid subscription");

        // The RFC 8291 header, then the record and its 16-byte GCM tag.
        assert_eq!(
            body.len(),
            16 + 4 + 1 + P256_PUBLIC_KEY + plaintext.len() + 1 + 16
        );
        assert_eq!(&body[16..20], &RECORD_SIZE.to_be_bytes());
        assert_eq!(body[20], P256_PUBLIC_KEY as u8);

        let ecdh = agree(private, &body);
        assert_eq!(
            decrypt(&ecdh, &public, &auth, &body).expect("the subscription decrypts it"),
            plaintext
        );
    }

    /// RFC 8291 Appendix A's inputs, intermediate values and final body, base64url without
    /// padding (the RFC's whitespace removed).
    #[test]
    fn rfc8291_appendix_a_encrypts_to_the_appendix_body() {
        let ua_public = decode_key(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        )
        .unwrap();
        let as_public = decode_key(
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
        )
        .unwrap();
        let auth_secret = decode_key("BTBZMqHH6r4Tts7J_aSIgg").unwrap();
        let salt: [u8; 16] = decode_key("DGv6ra1nlYgDCS1FRnbzlw")
            .unwrap()
            .try_into()
            .unwrap();
        let ecdh_secret = decode_key("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs").unwrap();

        let body = encrypt_with(
            &ecdh_secret,
            &ua_public,
            &as_public,
            &auth_secret,
            &salt,
            b"When I grow up, I want to be a watermelon",
        )
        .expect("the RFC's inputs");
        assert_eq!(
            URL_SAFE_NO_PAD.encode(&body),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml\
             mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT\
             pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );

        let prk_key = hkdf_extract(&auth_secret, &ecdh_secret);
        assert_eq!(
            URL_SAFE_NO_PAD.encode(prk_key),
            "Snr3JMxaHVDXHWJn5wdC52WjpCtd2EIEGBykDcZW32k"
        );
        let mut auth_info = AUTH_INFO.to_vec();
        auth_info.extend_from_slice(&ua_public);
        auth_info.extend_from_slice(&as_public);
        let ikm = hkdf_expand(&prk_key, &auth_info, 32);
        assert_eq!(
            URL_SAFE_NO_PAD.encode(&ikm),
            "S4lYMb_L0FxCeq0WhDx813KgSYqU26kOyzWUdsXYyrg"
        );
        let prk = hkdf_extract(&salt, &ikm);
        assert_eq!(
            URL_SAFE_NO_PAD.encode(prk),
            "09_eUZGrsvxChDCGRCdkLiDXrReGOEVeSCdCcPBSJSc"
        );
        assert_eq!(
            URL_SAFE_NO_PAD.encode(hkdf_expand(&prk, CEK_INFO, 16)),
            "oIhVW04MRdy2XN9CiKLxTg"
        );
        assert_eq!(
            URL_SAFE_NO_PAD.encode(hkdf_expand(&prk, NONCE_INFO, 12)),
            "4h_95klXJ5E_qnoN"
        );
    }

    #[test]
    fn encrypt_refuses_a_payload_that_does_not_fit_one_record() {
        let (_, public, auth) = subscription();
        let largest = vec![b'x'; RECORD_SIZE as usize - 17];
        assert!(encrypt(&public, &auth, &largest).is_ok(), "exactly 4096");

        let mut too_large = largest;
        too_large.push(b'x');
        assert_eq!(
            encrypt(&public, &auth, &too_large).unwrap_err(),
            "the payload does not fit one 4096-byte record"
        );
    }

    #[test]
    fn the_wrong_auth_secret_or_a_tampered_body_gives_nothing() {
        let (private, public, auth) = subscription();
        let body = encrypt(&public, &auth, b"hello").expect("a valid subscription");
        let ecdh = agree(private, &body);

        // Another auth secret derives another key: GCM refuses it.
        let mut other_auth = auth.clone();
        other_auth[0] ^= 0xff;
        assert!(
            decrypt(&ecdh, &public, &other_auth, &body).is_none(),
            "a different auth secret must not decrypt"
        );

        let mut tampered = body.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xff;
        assert!(
            decrypt(&ecdh, &public, &auth, &tampered).is_none(),
            "a changed tag must not authenticate"
        );
    }

    #[test]
    fn encrypt_refuses_a_key_that_is_not_a_p256_point() {
        let (_, public, auth) = subscription();
        assert!(encrypt(&[0x04; 64], &auth, b"x").is_err(), "64 bytes");
        assert!(encrypt(&[0x04; 66], &auth, b"x").is_err(), "66 bytes");
        assert!(
            encrypt(&[0x03; 65], &auth, b"x").is_err(),
            "not uncompressed"
        );
        assert!(encrypt(&[0u8; 65], &auth, b"x").is_err(), "not a point");
        assert!(
            encrypt(&public, &[0u8; 15], b"x").is_err(),
            "auth is 15 bytes"
        );
        assert!(
            encrypt(&public, &[0u8; 17], b"x").is_err(),
            "auth is 17 bytes"
        );
    }

    #[test]
    fn a_subscription_is_upserted_by_user_and_endpoint() {
        let mut push = Push::new();
        assert_eq!(
            decode_key(&push.vapid_public_key).unwrap().len(),
            P256_PUBLIC_KEY
        );

        let subscription = |endpoint: &str, auth: &str| Subscription {
            user_id: "me".into(),
            endpoint: endpoint.into(),
            p256dh: "p256dh".into(),
            auth: auth.into(),
            user_agent: None,
        };
        push.subscribe(subscription("https://ntfy.sh/a", "one"));
        push.subscribe(subscription("https://ntfy.sh/b", "two"));
        push.subscribe(subscription("https://ntfy.sh/a", "again"));

        assert_eq!(push.subscriptions.len(), 2, "the same endpoint is replaced");
        assert_eq!(
            push.subscription("me", Some("https://ntfy.sh/a"))
                .expect("stored")
                .auth,
            "again"
        );
        assert_eq!(
            push.subscription("me", None).expect("the last one").auth,
            "again"
        );
        assert!(push.subscription("someone else", None).is_none());

        push.unsubscribe("me", "https://ntfy.sh/a");
        assert!(push.subscription("me", Some("https://ntfy.sh/a")).is_none());
        assert_eq!(push.subscriptions.len(), 1);
    }
}
