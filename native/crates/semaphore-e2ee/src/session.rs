//! The proof a device sends when it registers in a session: its sign key signs, under the label
//! `session`, user id 16 ‖ session id 16 ‖ role 1 ‖ suite 1 ‖ sign key 32 ‖ seal key 32.
//! Public keys alone are therefore not enough to take a listed device's place.

use crate::list::SUITE_DEVICE;
use crate::{
    ReadError, Reason, Role, SealKey, SessionId, SignKey, SigningKey, UserId, label, verify,
};

const BODY: usize = 16 + 16 + 1 + 1 + 32 + 32;

/// The signed bytes, without the label.
pub fn session_body(
    user: UserId,
    session: SessionId,
    role: Role,
    sign: &SignKey,
    seal: &SealKey,
) -> [u8; BODY] {
    let mut out = [0; BODY];
    out[..16].copy_from_slice(&user.0);
    out[16..32].copy_from_slice(&session.0);
    out[32] = role as u8;
    out[33] = SUITE_DEVICE;
    out[34..66].copy_from_slice(sign.as_bytes());
    out[66..].copy_from_slice(seal.as_bytes());
    out
}

impl SigningKey {
    /// The proof that this device, with this seal key, asks to stand in `session`.
    pub fn sign_session(
        &self,
        user: UserId,
        session: SessionId,
        role: Role,
        seal: &SealKey,
    ) -> [u8; 64] {
        let body = session_body(user, session, role, &self.public(), seal);
        self.sign_labeled(label::SESSION, &body)
    }
}

/// Check a proof against what the registration names.
pub fn check_session(
    user: UserId,
    session: SessionId,
    role: Role,
    sign: &SignKey,
    seal: &SealKey,
    proof: &[u8],
) -> Result<(), ReadError> {
    let proof: &[u8; 64] = proof
        .try_into()
        .map_err(|_| ReadError::new(1, Reason::Size))?;
    let body = session_body(user, session, role, sign, seal);
    verify(sign.as_bytes(), label::SESSION, &body, proof)
        .map_err(|error| ReadError::new(1, Reason::Signature(error)))
}
