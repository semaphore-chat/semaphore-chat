//! Approving a new device (N) from one already on the log (A), over a server that may lie.
//!
//! 1. N to A, [`Request`]: N's key, and a commitment to a random number rN.
//! 2. A to N, [`Reply`]: A's key, the identity, the head of the log, and a commitment to a random
//!    number rA that covers all of this and message 1.
//! 3. N to A, [`Reveal`]: rN. A checks N's commitment.
//! 4. A to N, [`Opening`]: rA. A shows its digits; N checks A's commitment and shows its own.
//! 5. N to A, [`Confirmed`]: the person on N said the digits match. It holds N's proof, which
//!    names this attempt, A, N, the identity and the head.
//!
//! **Both** devices ask the person whether the digits match. A writes the "add" entry only with a
//! yes on both ([`Approver::approve`] takes message 5); N takes the log only as
//! [`Expected::accept`] allows.
//!
//! A yes belongs to the attempt whose digits were on the screen. The digits come only as
//! [`Shown`], and the call that takes the yes wants that value back: it is refused for any other
//! attempt, also one with the same attempt id.
//!
//! # Why both commit
//!
//! A server in the middle wants both screens to show the same digits although the two saw
//! different things. Each screen's digits hang on a number that is still hidden when the server
//! has to fix what it puts into them:
//!
//! - N's digits need rN. The server sends its message 2, with its commitment to rA, before it
//!   learns rN.
//! - A's digits need rA. The server sends its message 1, with its commitment to rN, before it
//!   learns rA.
//!
//! And the server learns neither side's digits before that side can show them: A's come with
//! message 4, and N's only exist once it has message 4. So whichever side the server talks to
//! first, the other's digits are a fresh draw and match with a chance of one in a million, and
//! dropping an attempt gives no free second draw.
//!
//! That chance is for **each attempt that A shows**, not for each press on N: whoever carries the
//! messages can keep N waiting and use the time for attempts on A. So every one of them counts
//! and is seen.
//!
//! # What the apps must do
//!
//! The library keeps nothing between attempts.
//!
//! - N starts an attempt only when the person asks. An attempt that ends for any reason needs a
//!   new press; N never retries by itself. It gives up when message 4 does not come within a
//!   short time.
//! - A shows every attempt, and each stays on its screen until the person dismisses it. The app
//!   limits how many may come in an hour.
//! - An [`Approver`] opens 5 attempts without a yes and then refuses
//!   ([`ApprovalError::TooManyAttempts`]) until [`Approver::allow_more`]. Keep one for as long
//!   as the app runs.
//! - A device that shows no digits on the other screen, or different ones, gets a no.
//!
//! A yes on N is what stops a server alone: it can answer N with a log of its own making, and
//! only the person sees that no other screen shows N's digits.

use crate::log::{Proof, Proven};
use crate::{
    AttemptId, DeviceKey, DeviceLog, Hash, Known, LogError, MAX_ENTRIES, PinError, Pinned,
    Proposed, PublicKey, Random, Scope, framed, hash, label, parse_key,
};
use std::fmt;
use subtle::ConstantTimeEq;

const VERSION: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ApprovalError {
    #[error("not an approval message")]
    Encoding,
    #[error("the message is from a newer version of the app")]
    UnknownVersion,
    #[error("this attempt does not expect that now")]
    OutOfOrder,
    #[error("the message is for another attempt")]
    WrongAttempt,
    #[error("that is not the key of this attempt")]
    WrongKey,
    #[error("a key is not a new device's valid key")]
    BadKey,
    #[error("the approving device is not on the log")]
    NotActive,
    #[error("the message names no possible log head")]
    Head,
    #[error("a random number is not the one committed to")]
    Commitment,
    #[error("the log is of another identity")]
    OtherIdentity,
    #[error("the log does not contain the head shown during approval")]
    NotTheSameLog,
    #[error("the log does not hold this device as added by the approving device")]
    NotAdded,
    #[error("too many approval attempts without a yes")]
    TooManyAttempts,
    #[error(transparent)]
    Log(#[from] LogError),
    #[error(transparent)]
    Pin(#[from] PinError),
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
    pub commitment: Hash,
}

/// Message 3, N to A: rN.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reveal {
    pub attempt: AttemptId,
    pub random: Random,
}

/// Message 4, A to N: rA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    pub attempt: AttemptId,
    pub random: Random,
}

/// Message 5, N to A: the person on N said yes. It holds N's proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmed {
    pub attempt: AttemptId,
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
            Some((&[version, _], _)) if version != VERSION => Err(ApprovalError::UnknownVersion),
            Some((&[_, m], rest)) if m == message && rest.len() == length => Ok(Self(rest)),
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
        encode(1, &[&self.attempt.0, &self.key.0, &self.commitment.0])
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ApprovalError> {
        let mut f = Fields::open(bytes, 1, 80)?;
        Ok(Self {
            attempt: AttemptId(f.take()?),
            key: PublicKey(f.take()?),
            commitment: Hash(f.take()?),
        })
    }
}

impl Reply {
    pub fn to_bytes(&self) -> Vec<u8> {
        encode(
            2,
            &[
                &self.attempt.0,
                &self.key.0,
                &self.identity.0,
                &self.number.to_be_bytes(),
                &self.head.0,
                &self.commitment.0,
            ],
        )
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ApprovalError> {
        let mut f = Fields::open(bytes, 2, 148)?;
        Ok(Self {
            attempt: AttemptId(f.take()?),
            key: PublicKey(f.take()?),
            identity: Hash(f.take()?),
            number: u32::from_be_bytes(f.take()?),
            head: Hash(f.take()?),
            commitment: Hash(f.take()?),
        })
    }
}

impl Reveal {
    pub fn to_bytes(&self) -> Vec<u8> {
        encode(3, &[&self.attempt.0, &self.random.0])
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ApprovalError> {
        let mut f = Fields::open(bytes, 3, 48)?;
        Ok(Self {
            attempt: AttemptId(f.take()?),
            random: Random(f.take()?),
        })
    }
}

impl Opening {
    pub fn to_bytes(&self) -> Vec<u8> {
        encode(4, &[&self.attempt.0, &self.random.0])
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ApprovalError> {
        let mut f = Fields::open(bytes, 4, 48)?;
        Ok(Self {
            attempt: AttemptId(f.take()?),
            random: Random(f.take()?),
        })
    }
}

impl Confirmed {
    pub fn to_bytes(&self) -> Vec<u8> {
        encode(5, &[&self.attempt.0, &self.proof])
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ApprovalError> {
        let mut f = Fields::open(bytes, 5, 80)?;
        Ok(Self {
            attempt: AttemptId(f.take()?),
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
        let (words, _) = seed.0.as_chunks::<4>();
        if let Some(word) = words
            .iter()
            .map(|w| u32::from_be_bytes(*w))
            .find(|w| *w < LIMIT)
        {
            return Digits(word % 1_000_000);
        }
        seed = hash(&[label::DIGITS, &seed.0]);
    }
}

/// N's commitment to rN.
fn new_commitment(scope: &Scope, attempt: AttemptId, key: &PublicKey, random: &Random) -> Hash {
    hash(&[
        label::NEW_COMMITMENT,
        &attempt.0,
        &framed(scope),
        &key.0,
        &random.0,
    ])
}

/// A's commitment to rA: everything it says in message 2, and all of message 1. The commitment
/// in `reply` itself is not read.
fn old_commitment(scope: &Scope, request: &Request, reply: &Reply, random: &Random) -> Hash {
    hash(&[
        label::OLD_COMMITMENT,
        &reply.attempt.0,
        &framed(scope),
        &request.to_bytes(),
        &reply.key.0,
        &reply.identity.0,
        &reply.number.to_be_bytes(),
        &reply.head.0,
        &random.0,
    ])
}

fn digits(
    scope: &Scope,
    new_key: &PublicKey,
    reply: &Reply,
    new_random: &Random,
    old_random: &Random,
) -> Digits {
    six_digits(hash(&[
        label::DIGITS,
        &reply.attempt.0,
        &framed(scope),
        &new_key.0,
        &reply.key.0,
        &reply.identity.0,
        &reply.number.to_be_bytes(),
        &reply.head.0,
        &new_random.0,
        &old_random.0,
    ]))
}

/// One attempt's digits, on either device, and which attempt they are of: the reply's commitment
/// covers both keys and messages 1 and 2. Only [`Approver::reveal`] and [`Joiner::opening`] make
/// one. Keep it with the screen that shows it and hand it back with the person's yes.
#[derive(Debug)]
pub struct Shown {
    reply: Reply,
    digits: Digits,
}

impl Shown {
    pub fn digits(&self) -> Digits {
        self.digits
    }
}

fn same(a: &Hash, b: &Hash) -> bool {
    a.0.ct_eq(&b.0).into()
}

enum JoinerState {
    Waiting,
    Replied(Reply),
    Shown(Reply),
    Over,
}

/// The new device's side of one attempt.
pub struct Joiner {
    scope: Scope,
    request: Request,
    random: Random,
    state: JoinerState,
}

impl Joiner {
    /// Call only when the person asks, on this device, to have it approved. `attempt` and
    /// `random` are fresh random bytes.
    pub fn start(
        scope: &Scope,
        key: &DeviceKey,
        attempt: AttemptId,
        random: Random,
    ) -> (Self, Request) {
        let request = Request {
            attempt,
            key: key.public(),
            commitment: new_commitment(scope, attempt, &key.public(), &random),
        };
        let joiner = Self {
            scope: scope.clone(),
            request: request.clone(),
            random,
            state: JoinerState::Waiting,
        };
        (joiner, request)
    }

    /// Take message 2: message 3 to send.
    pub fn reply(&mut self, reply: &Reply) -> Result<Reveal, ApprovalError> {
        if reply.attempt != self.request.attempt {
            return Err(ApprovalError::WrongAttempt);
        }
        if !matches!(self.state, JoinerState::Waiting) {
            return Err(ApprovalError::OutOfOrder);
        }
        self.state = JoinerState::Over;
        if parse_key(&reply.key).is_none() || reply.key == self.request.key {
            return Err(ApprovalError::BadKey);
        }
        if reply.number == 0 || reply.number as usize >= MAX_ENTRIES {
            return Err(ApprovalError::Head);
        }
        self.state = JoinerState::Replied(reply.clone());
        Ok(Reveal {
            attempt: reply.attempt,
            random: self.random.clone(),
        })
    }

    /// Take message 4: the digits to show.
    pub fn opening(&mut self, opening: &Opening) -> Result<Shown, ApprovalError> {
        if opening.attempt != self.request.attempt {
            return Err(ApprovalError::WrongAttempt);
        }
        let JoinerState::Replied(reply) = &self.state else {
            return Err(ApprovalError::OutOfOrder);
        };
        let reply = reply.clone();
        self.state = JoinerState::Over;
        let expected = old_commitment(&self.scope, &self.request, &reply, &opening.random);
        if !same(&expected, &reply.commitment) {
            return Err(ApprovalError::Commitment);
        }
        let shown = Shown {
            digits: digits(
                &self.scope,
                &self.request.key,
                &reply,
                &self.random,
                &opening.random,
            ),
            reply: reply.clone(),
        };
        self.state = JoinerState::Shown(reply);
        Ok(shown)
    }

    /// Call only when the person says, on this device, that both screens show the same digits:
    /// `shown` is what was on this one. Gives message 5 to send, and what to save until the log
    /// with this device arrives.
    pub fn confirm(
        &mut self,
        key: &DeviceKey,
        shown: &Shown,
    ) -> Result<(Confirmed, Expected), ApprovalError> {
        let JoinerState::Shown(reply) = &self.state else {
            return Err(ApprovalError::OutOfOrder);
        };
        if shown.reply != *reply {
            return Err(ApprovalError::WrongAttempt);
        }
        if key.public() != self.request.key {
            return Err(ApprovalError::WrongKey);
        }
        let proven = Proven {
            scope: &self.scope,
            attempt: reply.attempt,
            identity: &reply.identity,
            seen: reply.number,
            head: &reply.head,
            approver: &reply.key,
            subject: &self.request.key,
        };
        let confirmed = Confirmed {
            attempt: reply.attempt,
            proof: key.sign(&proven.message()),
        };
        let expected = Expected {
            scope: self.scope.clone(),
            key: self.request.key,
            approver: reply.key,
            identity: reply.identity,
            number: reply.number,
            head: reply.head,
            used: false,
        };
        self.state = JoinerState::Over;
        Ok((confirmed, expected))
    }
}

/// The log a new device waits for after its person said yes. It holds no secret, so it can be
/// saved and read back after a restart. Delete the saved copy once [`Expected::accept`] worked.
#[derive(Debug)]
pub struct Expected {
    scope: Scope,
    key: PublicKey,
    approver: PublicKey,
    identity: Hash,
    number: u32,
    head: Hash,
    used: bool,
}

impl Expected {
    /// The scope is not saved: the app knows its server and user.
    pub fn to_bytes(&self) -> Vec<u8> {
        encode(
            6,
            &[
                &self.key.0,
                &self.approver.0,
                &self.identity.0,
                &self.number.to_be_bytes(),
                &self.head.0,
            ],
        )
    }

    pub fn from_bytes(scope: &Scope, bytes: &[u8]) -> Result<Self, ApprovalError> {
        let mut f = Fields::open(bytes, 6, 132)?;
        Ok(Self {
            scope: scope.clone(),
            key: PublicKey(f.take()?),
            approver: PublicKey(f.take()?),
            identity: Hash(f.take()?),
            number: u32::from_be_bytes(f.take()?),
            head: Hash(f.take()?),
            used: false,
        })
    }

    /// Whether `log` is the one of the attempt, with this device added by the approving device.
    /// It gives the log and the pin to save. A refused log may be followed by a newer one; after
    /// a yes it refuses, and the pin is used from then on.
    ///
    /// `known` is what the app has of its own user's log, checked as [`DeviceLog::open`] does, so
    /// a saved copy read back after the pin was saved can't take the pin back.
    pub fn accept(
        &mut self,
        log: &[u8],
        known: Known,
    ) -> Result<(DeviceLog, Pinned), ApprovalError> {
        if self.used {
            return Err(ApprovalError::OutOfOrder);
        }
        let log = DeviceLog::verify(&self.scope, log)?;
        log.against(known)?;
        if log.identity() != self.identity {
            return Err(ApprovalError::OtherIdentity);
        }
        if log.hash_at(self.number) != Some(self.head) {
            return Err(ApprovalError::NotTheSameLog);
        }
        match log.added(&self.key) {
            Some((number, signer))
                if number > self.number && signer == self.approver && log.is_active(&self.key) =>
            {
                self.used = true;
                let pin = log.pin();
                Ok((log, pin))
            }
            _ => Err(ApprovalError::NotAdded),
        }
    }
}

struct Attempt {
    scope: Scope,
    request: Request,
    reply: Reply,
    random: Random,
    revealed: bool,
}

/// Attempts an [`Approver`] opens without a yes before it refuses.
const MAX_ATTEMPTS: u32 = 5;

/// The approving device's side. It holds at most one open attempt: keep one of these.
#[derive(Default)]
pub struct Approver {
    open: Option<Attempt>,
    /// Attempts opened since the last yes.
    attempts: u32,
}

impl Approver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take message 1: message 2 to send. It ends the attempt that was open, also when it fails.
    /// `random` is fresh random bytes.
    pub fn start(
        &mut self,
        key: &DeviceKey,
        log: &DeviceLog,
        request: &Request,
        random: Random,
    ) -> Result<Reply, ApprovalError> {
        self.cancel();
        if self.attempts >= MAX_ATTEMPTS {
            return Err(ApprovalError::TooManyAttempts);
        }
        if !log.is_active(&key.public()) {
            return Err(ApprovalError::NotActive);
        }
        if parse_key(&request.key).is_none() || log.has_key(&request.key) {
            return Err(ApprovalError::BadKey);
        }
        log.room()?;
        let mut reply = Reply {
            attempt: request.attempt,
            key: key.public(),
            identity: log.identity(),
            number: log.number(),
            head: log.head(),
            commitment: Hash([0; 32]),
        };
        reply.commitment = old_commitment(log.scope(), request, &reply, &random);
        self.open = Some(Attempt {
            scope: log.scope().clone(),
            request: request.clone(),
            reply: reply.clone(),
            random,
            revealed: false,
        });
        self.attempts += 1;
        Ok(reply)
    }

    /// Call only when the person, on this device, asks to go on after
    /// [`ApprovalError::TooManyAttempts`].
    pub fn allow_more(&mut self) {
        self.attempts = 0;
    }

    /// Take message 3: message 4 to send, and the digits to show. They come together because the
    /// server can work out the digits from message 4: show them whether or not it arrives. A
    /// wrong message 3 ends the attempt.
    pub fn reveal(&mut self, reveal: &Reveal) -> Result<(Opening, Shown), ApprovalError> {
        let attempt = self.open.as_mut().ok_or(ApprovalError::OutOfOrder)?;
        if reveal.attempt != attempt.request.attempt {
            return Err(ApprovalError::WrongAttempt);
        }
        if attempt.revealed {
            return Err(ApprovalError::OutOfOrder);
        }
        let expected = new_commitment(
            &attempt.scope,
            attempt.request.attempt,
            &attempt.request.key,
            &reveal.random,
        );
        if !same(&expected, &attempt.request.commitment) {
            self.cancel();
            return Err(ApprovalError::Commitment);
        }
        attempt.revealed = true;
        let opening = Opening {
            attempt: attempt.request.attempt,
            random: attempt.random.clone(),
        };
        let shown = Shown {
            digits: digits(
                &attempt.scope,
                &attempt.request.key,
                &attempt.reply,
                &reveal.random,
                &attempt.random,
            ),
            reply: attempt.reply.clone(),
        };
        Ok((opening, shown))
    }

    /// Call only when the person says, on this device, that the digits match: `shown` is what
    /// was on the screen. With message 5 from the new device it gives the entry that adds it.
    /// `log` may have grown since message 2. If the server did not take the entry, call again
    /// with the newer log.
    pub fn approve(
        &mut self,
        key: &DeviceKey,
        log: &DeviceLog,
        shown: &Shown,
        confirmed: &Confirmed,
    ) -> Result<Proposed, ApprovalError> {
        let attempt = self.open.as_ref().ok_or(ApprovalError::OutOfOrder)?;
        if !attempt.revealed {
            return Err(ApprovalError::OutOfOrder);
        }
        if shown.reply != attempt.reply {
            return Err(ApprovalError::WrongAttempt);
        }
        if confirmed.attempt != attempt.request.attempt {
            return Err(ApprovalError::WrongAttempt);
        }
        if key.public() != attempt.reply.key {
            return Err(ApprovalError::WrongKey);
        }
        // The identity covers the scope.
        if log.identity() != attempt.reply.identity {
            return Err(ApprovalError::OtherIdentity);
        }
        if log.hash_at(attempt.reply.number) != Some(attempt.reply.head) {
            return Err(ApprovalError::NotTheSameLog);
        }
        let proof = Proof {
            seen: attempt.reply.number,
            attempt: confirmed.attempt,
            signature: confirmed.proof,
        };
        let next = log.add(key, attempt.request.key, proof)?;
        self.attempts = 0;
        Ok(Proposed::new(next))
    }

    /// Drop the open attempt: the person said no, or closed it, or it took too long.
    pub fn cancel(&mut self) {
        self.open = None;
    }
}

#[cfg(test)]
mod tests;
