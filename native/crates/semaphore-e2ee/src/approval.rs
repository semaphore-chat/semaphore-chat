//! Approving a new device (N) from one already on the log (A), over a server that may lie.
//!
//! 1. N to A, [`Request`]: N's key, and a commitment to a random number rN.
//! 2. A to N, [`Reply`]: A's key, the identity, the head of the log, and a random number rA.
//! 3. N to A, [`Reveal`]: rN, and N's proof that it holds its key.
//!
//! Both then show six digits made from all of it, and **both** ask the person whether they match.
//! A yes on A writes the "add" entry ([`Approver::approve`]); a yes on N lets it take the log
//! ([`Joiner::confirm`]).
//!
//! # Why one commitment is enough
//!
//! A server in the middle wants both screens to show the same digits although the two saw
//! different things. Each screen's digits hang on a number the server does not know when it has
//! to fix everything else that goes into them:
//!
//! - Toward A, the server commits (to its own number, or passes N's commitment on) before A
//!   draws rA. So it fixes A's other inputs before it knows the last one.
//! - Toward N, whatever the server says in message 2, its own rA included, is fixed before N
//!   reveals rN.
//!
//! So whichever side the server talks to first, the second screen's digits are a fresh draw, and
//! match with a chance of one in a million. A need not commit: its number is fixed before N
//! reveals. A second message 2 or 3 is refused, so one attempt draws once.
//!
//! The library keeps nothing between attempts. The app must show each request as its own prompt
//! and limit how often one may come.
//!
//! # Why N asks too
//!
//! N can't tell from the messages or the log that a person approved it: a server can answer N
//! with a log of its own making, and add N to it. Only the person sees that no other screen shows
//! N's digits. So [`Joiner::accept`] refuses until [`Joiner::confirm`] was called. If the digits
//! differ, or no other screen shows any, drop the attempt.

use crate::{
    DeviceKey, DeviceLog, Hash, LogError, MAX_ENTRIES, Pinned, Proof, PublicKey, framed, hash,
    label, log::proof_message, parse_key, verify,
};
use std::fmt;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const VERSION: u8 = 1;

/// Names one attempt: 16 random bytes from N.
pub type AttemptId = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ApprovalError {
    #[error("not an approval message of this version")]
    Encoding,
    #[error("this attempt does not expect that now")]
    OutOfOrder,
    #[error("the message is for another attempt")]
    WrongAttempt,
    #[error("that is not the key of this step")]
    WrongKey,
    #[error("a key is not a new device's valid key")]
    BadKey,
    #[error("the approving device is not on the log")]
    NotActive,
    #[error("the message names no possible log head")]
    Head,
    #[error("the new device's number is not the one it committed to")]
    Commitment,
    #[error("the new device did not prove that it holds its key")]
    Proof,
    #[error("the log is of another identity")]
    OtherIdentity,
    #[error("the log does not contain the head shown during approval")]
    NotTheSameLog,
    #[error("the log does not hold this device as added by the approving device")]
    NotAdded,
    #[error(transparent)]
    Log(#[from] LogError),
}

/// Message 1, N to A.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub attempt: AttemptId,
    pub key: PublicKey,
    pub commitment: Hash,
}

/// Message 2, A to N.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub attempt: AttemptId,
    pub key: PublicKey,
    pub identity: Hash,
    pub number: u32,
    pub head: Hash,
    pub random: [u8; 32],
}

/// Message 3, N to A.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reveal {
    pub attempt: AttemptId,
    pub random: [u8; 32],
    pub proof: [u8; 64],
}

/// Each message on the wire: version, message number, then its fields in order, all of fixed
/// size.
fn encode(message: u8, fields: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![VERSION, message];
    for field in fields {
        out.extend_from_slice(field);
    }
    out
}

struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn open(bytes: &'a [u8], message: u8, length: usize) -> Result<Self, ApprovalError> {
        match bytes.split_first_chunk::<2>() {
            Some((&[VERSION, m], rest)) if m == message && rest.len() == length => Ok(Self(rest)),
            _ => Err(ApprovalError::Encoding),
        }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], ApprovalError> {
        let (head, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(ApprovalError::Encoding)?;
        self.0 = rest;
        Ok(*head)
    }
}

impl Request {
    pub fn to_bytes(&self) -> Vec<u8> {
        encode(1, &[&self.attempt, &self.key, &self.commitment])
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ApprovalError> {
        let mut f = Fields::open(bytes, 1, 80)?;
        Ok(Self {
            attempt: f.take()?,
            key: f.take()?,
            commitment: f.take()?,
        })
    }
}

impl Reply {
    pub fn to_bytes(&self) -> Vec<u8> {
        encode(
            2,
            &[
                &self.attempt,
                &self.key,
                &self.identity,
                &self.number.to_be_bytes(),
                &self.head,
                &self.random,
            ],
        )
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ApprovalError> {
        let mut f = Fields::open(bytes, 2, 148)?;
        Ok(Self {
            attempt: f.take()?,
            key: f.take()?,
            identity: f.take()?,
            number: u32::from_be_bytes(f.take()?),
            head: f.take()?,
            random: f.take()?,
        })
    }
}

impl Reveal {
    pub fn to_bytes(&self) -> Vec<u8> {
        encode(3, &[&self.attempt, &self.random, &self.proof])
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ApprovalError> {
        let mut f = Fields::open(bytes, 3, 112)?;
        Ok(Self {
            attempt: f.take()?,
            random: f.take()?,
            proof: f.take()?,
        })
    }
}

/// The six digits both screens show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digits(u32);

impl fmt::Display for Digits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:06}", self.0)
    }
}

/// An even choice among a million: words at or above the last whole multiple are skipped, and if
/// a whole hash is skipped it is hashed again.
fn six_digits(mut seed: Hash) -> Digits {
    const LIMIT: u32 = u32::MAX / 1_000_000 * 1_000_000;
    loop {
        let (words, _) = seed.as_chunks::<4>();
        if let Some(word) = words
            .iter()
            .map(|w| u32::from_be_bytes(*w))
            .find(|w| *w < LIMIT)
        {
            return Digits(word % 1_000_000);
        }
        seed = hash(&[label::DIGITS, &seed]);
    }
}

fn commitment(attempt: &AttemptId, scope: &[u8], key: &PublicKey, random: &[u8; 32]) -> Hash {
    hash(&[label::COMMITMENT, attempt, &framed(scope), key, random])
}

fn digits(scope: &[u8], new_key: &PublicKey, reply: &Reply, new_random: &[u8; 32]) -> Digits {
    six_digits(hash(&[
        label::DIGITS,
        &reply.attempt,
        &framed(scope),
        new_key,
        &reply.key,
        &reply.identity,
        &reply.number.to_be_bytes(),
        &reply.head,
        new_random,
        &reply.random,
    ]))
}

enum JoinerState {
    Waiting,
    Shown(Reply),
    Confirmed(Reply),
    Failed,
}

/// The new device's side of one attempt.
pub struct Joiner {
    scope: Vec<u8>,
    attempt: AttemptId,
    key: PublicKey,
    random: Zeroizing<[u8; 32]>,
    state: JoinerState,
}

impl Joiner {
    /// `attempt` and `random` are fresh random bytes.
    pub fn start(
        scope: &[u8],
        key: &DeviceKey,
        attempt: AttemptId,
        random: [u8; 32],
    ) -> (Self, Request) {
        let request = Request {
            attempt,
            key: key.public(),
            commitment: commitment(&attempt, scope, &key.public(), &random),
        };
        let joiner = Self {
            scope: scope.to_vec(),
            attempt,
            key: key.public(),
            random: Zeroizing::new(random),
            state: JoinerState::Waiting,
        };
        (joiner, request)
    }

    /// Take message 2: message 3 to send, and the digits to show.
    pub fn reply(
        &mut self,
        key: &DeviceKey,
        reply: &Reply,
    ) -> Result<(Reveal, Digits), ApprovalError> {
        if reply.attempt != self.attempt {
            return Err(ApprovalError::WrongAttempt);
        }
        if !matches!(self.state, JoinerState::Waiting) {
            return Err(ApprovalError::OutOfOrder);
        }
        if key.public() != self.key {
            return Err(ApprovalError::WrongKey);
        }
        self.state = JoinerState::Failed;
        if parse_key(&reply.key).is_none() || reply.key == self.key {
            return Err(ApprovalError::BadKey);
        }
        if reply.number == 0 || reply.number as usize >= MAX_ENTRIES {
            return Err(ApprovalError::Head);
        }
        let proof = Proof::sign(key, &self.scope, &reply.identity, reply.number, &reply.head);
        let reveal = Reveal {
            attempt: self.attempt,
            random: *self.random,
            proof: proof.signature,
        };
        let digits = digits(&self.scope, &self.key, reply, &self.random);
        self.state = JoinerState::Shown(reply.clone());
        Ok((reveal, digits))
    }

    /// Call only when the person says, on this device, that both screens show the same digits.
    pub fn confirm(&mut self) -> Result<(), ApprovalError> {
        let JoinerState::Shown(reply) = &self.state else {
            return Err(ApprovalError::OutOfOrder);
        };
        self.state = JoinerState::Confirmed(reply.clone());
        Ok(())
    }

    /// Whether `log` is the one of this attempt with this device added by A. It returns the pin
    /// to save. It may be asked again with a newer log, and refuses before [`Self::confirm`].
    pub fn accept(&self, log: &DeviceLog) -> Result<Pinned, ApprovalError> {
        let JoinerState::Confirmed(reply) = &self.state else {
            return Err(ApprovalError::OutOfOrder);
        };
        if log.scope() != self.scope || log.identity() != reply.identity {
            return Err(ApprovalError::OtherIdentity);
        }
        if log.hash_at(reply.number) != Some(reply.head) {
            return Err(ApprovalError::NotTheSameLog);
        }
        match log.added(&self.key) {
            Some((number, signer))
                if number > reply.number && signer == reply.key && log.is_active(&self.key) =>
            {
                Ok(log.pin())
            }
            _ => Err(ApprovalError::NotAdded),
        }
    }
}

enum ApproverState {
    Waiting,
    Shown(Proof),
    Done,
    Failed,
}

/// The approving device's side of one attempt.
pub struct Approver {
    scope: Vec<u8>,
    request: Request,
    reply: Reply,
    state: ApproverState,
}

impl Approver {
    /// Take message 1: message 2 to send. `random` is fresh random bytes.
    pub fn start(
        key: &DeviceKey,
        log: &DeviceLog,
        request: &Request,
        random: [u8; 32],
    ) -> Result<(Self, Reply), ApprovalError> {
        if !log.is_active(&key.public()) {
            return Err(ApprovalError::NotActive);
        }
        if parse_key(&request.key).is_none() || log.has_key(&request.key) {
            return Err(ApprovalError::BadKey);
        }
        if log.number() as usize >= MAX_ENTRIES {
            return Err(LogError::TooLong.into());
        }
        let reply = Reply {
            attempt: request.attempt,
            key: key.public(),
            identity: log.identity(),
            number: log.number(),
            head: log.head(),
            random,
        };
        let approver = Self {
            scope: log.scope().to_vec(),
            request: request.clone(),
            reply: reply.clone(),
            state: ApproverState::Waiting,
        };
        Ok((approver, reply))
    }

    /// Take message 3: the digits to show. A wrong one ends the attempt.
    pub fn reveal(&mut self, reveal: &Reveal) -> Result<Digits, ApprovalError> {
        if reveal.attempt != self.request.attempt {
            return Err(ApprovalError::WrongAttempt);
        }
        if !matches!(self.state, ApproverState::Waiting) {
            return Err(ApprovalError::OutOfOrder);
        }
        self.state = ApproverState::Failed;
        let expected = commitment(
            &self.request.attempt,
            &self.scope,
            &self.request.key,
            &reveal.random,
        );
        if !bool::from(expected.ct_eq(&self.request.commitment)) {
            return Err(ApprovalError::Commitment);
        }
        let message = proof_message(
            &self.scope,
            &self.reply.identity,
            self.reply.number,
            &self.reply.head,
            &self.request.key,
        );
        if !verify(&self.request.key, &message, &reveal.proof) {
            return Err(ApprovalError::Proof);
        }
        self.state = ApproverState::Shown(Proof {
            seen: self.reply.number,
            signature: reveal.proof,
        });
        Ok(digits(
            &self.scope,
            &self.request.key,
            &self.reply,
            &reveal.random,
        ))
    }

    /// Call only when the person says the digits match: the log with the new device added. `log`
    /// may have grown since message 2.
    pub fn approve(
        &mut self,
        key: &DeviceKey,
        log: &DeviceLog,
    ) -> Result<DeviceLog, ApprovalError> {
        let ApproverState::Shown(proof) = &self.state else {
            return Err(ApprovalError::OutOfOrder);
        };
        if key.public() != self.reply.key {
            return Err(ApprovalError::WrongKey);
        }
        if log.scope() != self.scope || log.identity() != self.reply.identity {
            return Err(ApprovalError::OtherIdentity);
        }
        if log.hash_at(self.reply.number) != Some(self.reply.head) {
            return Err(ApprovalError::NotTheSameLog);
        }
        let next = log.add(key, self.request.key, proof.clone())?;
        self.state = ApproverState::Done;
        Ok(next)
    }
}

#[cfg(test)]
mod tests;
