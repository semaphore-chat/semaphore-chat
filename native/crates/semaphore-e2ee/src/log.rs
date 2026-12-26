//! The device log: a chain of signed "device added" and "device removed" entries.
//!
//! # Encoding, version 1
//!
//! A log is its entries one after another. All numbers are big-endian. One entry:
//!
//! | bytes | field |
//! |------:|-------|
//! | 2  | length of everything after these two bytes |
//! | 1  | version, 1 |
//! | 1  | kind: 1 first device, 2 add, 3 remove |
//! | 4  | number, from 1 |
//! | 32 | SHA-256 of the previous entry, all of its bytes; zeros for entry 1 |
//! | 32 | subject's key |
//! | 32 | signer's key |
//! | 4  | add only: the number of the head the new device was shown |
//! | 16 | add only: the approval attempt |
//! | 64 | add only: the new device's proof |
//! | 64 | signer's signature |
//!
//! The signature covers the entry label, the scope with its length (8 bytes), and the entry from
//! the version up to the signature. The scope is not stored: the reader knows whose log it asked
//! for. The proof covers the proof label, the scope with its length, the attempt, the identity,
//! the number and hash of the head the new device was shown, the approving device's key (the
//! entry's signer) and the new key. So only that device can use it. It does not fix the new
//! entry's own number: the log may grow while a person compares digits. A key can be added once
//! only.
//!
//! # Limits
//!
//! At most [`MAX_ACTIVE_DEVICES`] devices are active at a time and a log has at most
//! [`MAX_ENTRIES`] entries. A device is only added while there stays room to remove every active
//! one.
//!
//! # For the server
//!
//! It takes a new entry only if [`check_entry`] accepts it after the log it holds, so it needs
//! the same rules. A new first entry in place of a log goes through [`check_first`], and it
//! refuses a key that was ever on that person's or anyone's log. `tests/vectors.json` has
//! entries it must take and entries it must refuse.

use crate::{
    AttemptId, DeviceId, DeviceKey, Hash, PublicKey, Scope, Standing, device_id, framed, hash,
    label, parse_key, verify,
};

const VERSION: u8 = 1;
const FIRST: u8 = 1;
const ADD: u8 = 2;
const REMOVE: u8 = 3;

/// The longest entry (an add), with its two length bytes.
pub const MAX_ENTRY_BYTES: usize = 252;
pub const MAX_ACTIVE_DEVICES: usize = 10;
/// Room for about five hundred devices added and removed again.
pub const MAX_ENTRIES: usize = 1024;
pub const MAX_LOG_BYTES: usize = MAX_ENTRIES * MAX_ENTRY_BYTES;

/// Why a log, or an entry someone wants to write, is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LogError {
    #[error("the log is too long")]
    TooLong,
    #[error("the log is empty")]
    Empty,
    #[error("an entry is cut off or not encoded as version 1")]
    Encoding,
    #[error("the log was written by a newer version of the app")]
    UnknownVersion,
    #[error("the account has as many devices as it can have")]
    TooManyDevices,
    #[error("an entry is out of place")]
    Number,
    #[error("an entry does not follow the one before")]
    PreviousHash,
    #[error("the log does not start with a first device, or has a second one")]
    First,
    #[error("an entry is signed by a device that was not active")]
    SignerNotActive,
    #[error("a key was added that the log already had")]
    KeyUsedBefore,
    #[error("a device was removed that was not active")]
    NotActive,
    #[error("a key is not a valid Ed25519 key")]
    BadKey,
    #[error("a signature is wrong")]
    Signature,
    #[error("an added device did not prove that it holds its key")]
    Proof,
}

/// A new device's signature saying it wants to be added by this approving device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Proof {
    pub seen: u32,
    pub attempt: AttemptId,
    pub signature: [u8; 64],
}

/// What a [`Proof`] is about.
#[derive(Clone, Copy)]
pub(crate) struct Proven<'a> {
    pub scope: &'a Scope,
    pub attempt: AttemptId,
    pub identity: &'a Hash,
    pub seen: u32,
    pub head: &'a Hash,
    pub approver: &'a PublicKey,
    pub subject: &'a PublicKey,
}

impl Proven<'_> {
    pub(crate) fn message(&self) -> Vec<u8> {
        [
            label::PROOF,
            &framed(self.scope),
            &self.attempt.0,
            &self.identity.0,
            &self.seen.to_be_bytes(),
            &self.head.0,
            &self.approver.0,
            &self.subject.0,
        ]
        .concat()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    First,
    Add(Proof),
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub number: u32,
    pub previous: Hash,
    pub kind: Kind,
    pub subject: PublicKey,
    pub signer: PublicKey,
    pub signature: [u8; 64],
}

impl Entry {
    /// From the version up to the signature.
    fn body(&self) -> Vec<u8> {
        let kind = match self.kind {
            Kind::First => FIRST,
            Kind::Add(_) => ADD,
            Kind::Remove => REMOVE,
        };
        let mut out = vec![VERSION, kind];
        out.extend(self.number.to_be_bytes());
        out.extend(self.previous.0);
        out.extend(self.subject.0);
        out.extend(self.signer.0);
        if let Kind::Add(proof) = &self.kind {
            out.extend(proof.seen.to_be_bytes());
            out.extend(proof.attempt.0);
            out.extend(proof.signature);
        }
        out
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let body = self.body();
        let mut out = ((body.len() + 64) as u16).to_be_bytes().to_vec();
        out.extend(body);
        out.extend(self.signature);
        out
    }

    /// `raw` is one whole entry, length bytes included. Anything [`Entry::encode`] would not
    /// write is refused.
    fn decode(raw: &[u8]) -> Result<Self, LogError> {
        let mut r = Reader(raw);
        r.take::<2>()?;
        let [version] = r.take()?;
        let [kind] = r.take()?;
        if version != VERSION {
            return Err(LogError::UnknownVersion);
        }
        let number = u32::from_be_bytes(r.take()?);
        let previous = Hash(r.take()?);
        let subject = PublicKey(r.take()?);
        let signer = PublicKey(r.take()?);
        let kind = match kind {
            FIRST => Kind::First,
            ADD => Kind::Add(Proof {
                seen: u32::from_be_bytes(r.take()?),
                attempt: AttemptId(r.take()?),
                signature: r.take()?,
            }),
            REMOVE => Kind::Remove,
            _ => return Err(LogError::Encoding),
        };
        let entry = Self {
            number,
            previous,
            kind,
            subject,
            signer,
            signature: r.take()?,
        };
        if entry.encode() != raw {
            return Err(LogError::Encoding);
        }
        Ok(entry)
    }

    pub(crate) fn signed_message(&self, scope: &Scope) -> Vec<u8> {
        [label::ENTRY, &framed(scope), &self.body()].concat()
    }

    pub(crate) fn sign(mut self, scope: &Scope, key: &DeviceKey) -> Self {
        self.signature = key.sign(&self.signed_message(scope));
        self
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], LogError> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or(LogError::Encoding)?;
        self.0 = rest;
        Ok(*head)
    }
}

/// Cuts a log into entries, checking the caps before any other work.
fn split(mut bytes: &[u8]) -> Result<Vec<&[u8]>, LogError> {
    if bytes.len() > MAX_LOG_BYTES {
        return Err(LogError::TooLong);
    }
    let mut entries = Vec::new();
    while !bytes.is_empty() {
        if entries.len() == MAX_ENTRIES {
            return Err(LogError::TooLong);
        }
        let length = bytes.first_chunk::<2>().ok_or(LogError::Encoding)?;
        let end = 2 + usize::from(u16::from_be_bytes(*length));
        if end > bytes.len() {
            return Err(LogError::Encoding);
        }
        // Before the length: a later version may write longer entries.
        if end > 2 && bytes[2] != VERSION {
            return Err(LogError::UnknownVersion);
        }
        if end > MAX_ENTRY_BYTES {
            return Err(LogError::Encoding);
        }
        let (entry, rest) = bytes.split_at(end);
        entries.push(entry);
        bytes = rest;
    }
    if entries.is_empty() {
        return Err(LogError::Empty);
    }
    Ok(entries)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Checked {
    /// Where the entry ends in `bytes`.
    end: usize,
    hash: Hash,
    subject: PublicKey,
    signer: PublicKey,
    added: bool,
}

/// What an app remembers about a person's log, to refuse an older or different one later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pinned {
    pub identity: Hash,
    pub number: u32,
    pub head: Hash,
}

/// What the app knows about a person's log when it opens one.
#[derive(Clone, Copy, Debug)]
pub enum Known<'a> {
    /// Nothing: it has never seen one of this person, or the person started again on this device
    /// and this is the new log. Never to get past a [`PinError`].
    First,
    Pin(&'a Pinned),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PinError {
    #[error("the log is shorter than the one seen before")]
    Shorter,
    #[error("the log differs from the one seen before")]
    Different,
    /// The person started again, or the server is lying. Only a person may accept this.
    #[error("the log belongs to another identity")]
    OtherIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    #[error(transparent)]
    Log(#[from] LogError),
    #[error(transparent)]
    Pin(#[from] PinError),
    #[error("the server's log does not hold the entry written")]
    NotTaken,
}

/// An entry this device wrote and the server has not yet taken. It answers nothing and gives no
/// pin: another device may have written first.
///
/// A server that refuses an entry still has it, and it stays valid: after a refused removal or
/// approval, a dishonest server can put it in the log later.
#[derive(Debug)]
pub struct Proposed(DeviceLog);

impl Proposed {
    pub(crate) fn new(log: DeviceLog) -> Self {
        Self(log)
    }

    /// The bytes to send.
    pub fn entry(&self) -> &[u8] {
        self.0
            .entry(self.0.number())
            .expect("a proposed log ends in the new entry")
    }

    /// The server says it took the entry: check its log, which may have grown since, and get the
    /// pin to save. `known` is what the app has of this log now, checked as [`DeviceLog::open`]
    /// does: it may have seen a newer one since this entry was written.
    pub fn taken(&self, server_log: &[u8], known: Known) -> Result<(DeviceLog, Pinned), OpenError> {
        let log = DeviceLog::verify(&self.0.scope, server_log)?;
        log.against(known)?;
        // The entry names the hash of the one before, so this covers all before it too.
        if log.entry(self.0.number()) != Some(self.entry()) {
            return Err(OpenError::NotTaken);
        }
        let pin = log.pin();
        Ok((log, pin))
    }
}

/// Whether `entry` may start a new log in place of `old_log`, which is empty if the person has
/// none: it is a first entry, and its key was never on `old_log`. For the server.
///
/// The server must also refuse a key, in any entry, that was ever on that person's or anyone
/// else's log, so it keeps the keys of replaced logs. This sees only the one log given.
pub fn check_first(scope: &Scope, old_log: &[u8], entry: &[u8]) -> Result<(), LogError> {
    let mut new = DeviceLog::empty(scope);
    new.push(entry)?;
    if !old_log.is_empty() {
        let old = DeviceLog::verify(scope, old_log)?;
        if new.active.iter().any(|key| old.has_key(key)) {
            return Err(LogError::KeyUsedBefore);
        }
    }
    Ok(())
}

/// Whether `entry` may be written after `log`, which is empty for a first entry of a person with
/// no log. To replace a log, use [`check_first`]. For the server.
pub fn check_entry(scope: &Scope, log: &[u8], entry: &[u8]) -> Result<(), LogError> {
    let mut log = if log.is_empty() {
        DeviceLog::empty(scope)
    } else {
        DeviceLog::verify(scope, log)?
    };
    log.push(entry)
}

/// A checked log. It is only made by checking, so everything it answers can be trusted as far as
/// the crate's promises go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceLog {
    scope: Scope,
    bytes: Vec<u8>,
    entries: Vec<Checked>,
    identity: Hash,
    active: Vec<PublicKey>,
    removed: Vec<PublicKey>,
}

impl DeviceLog {
    fn empty(scope: &Scope) -> Self {
        Self {
            scope: scope.clone(),
            bytes: Vec::new(),
            entries: Vec::new(),
            identity: Hash([0; 32]),
            active: Vec::new(),
            removed: Vec::new(),
        }
    }

    /// Check a whole log of the person `scope` against what is known of it, and get the pin to
    /// save.
    pub fn open(scope: &Scope, bytes: &[u8], known: Known) -> Result<(Self, Pinned), OpenError> {
        let log = Self::verify(scope, bytes)?;
        log.against(known)?;
        let pin = log.pin();
        Ok((log, pin))
    }

    pub(crate) fn verify(scope: &Scope, bytes: &[u8]) -> Result<Self, LogError> {
        let entries = split(bytes)?;
        let mut log = Self::empty(scope);
        for raw in entries {
            log.push(raw)?;
        }
        Ok(log)
    }

    /// Whether one more device may be added.
    pub(crate) fn room(&self) -> Result<(), LogError> {
        if self.active.len() >= MAX_ACTIVE_DEVICES {
            return Err(LogError::TooManyDevices);
        }
        // The new entry, then one removal for every device, the new one too.
        if self.entries.len() + 1 + self.active.len() + 1 > MAX_ENTRIES {
            return Err(LogError::TooLong);
        }
        Ok(())
    }

    /// The only way a log grows, when reading and when writing.
    fn push(&mut self, raw: &[u8]) -> Result<(), LogError> {
        let entry = Entry::decode(raw)?;
        if entry.number as usize != self.entries.len() + 1 {
            return Err(LogError::Number);
        }
        if entry.previous != self.head() {
            return Err(LogError::PreviousHash);
        }
        if self.entries.is_empty() {
            if entry.kind != Kind::First || entry.subject != entry.signer {
                return Err(LogError::First);
            }
        } else if entry.kind == Kind::First {
            return Err(LogError::First);
        } else if !self.active.contains(&entry.signer) {
            return Err(LogError::SignerNotActive);
        }
        match entry.kind {
            Kind::Remove if !self.active.contains(&entry.subject) => {
                return Err(LogError::NotActive);
            }
            Kind::Add(_) if self.has_key(&entry.subject) => return Err(LogError::KeyUsedBefore),
            Kind::Add(_) => self.room()?,
            _ => {}
        }
        // The signer is the subject or an active device, so its key was checked here before.
        if parse_key(&entry.subject).is_none() {
            return Err(LogError::BadKey);
        }
        if !verify(
            &entry.signer,
            &entry.signed_message(&self.scope),
            &entry.signature,
        ) {
            return Err(LogError::Signature);
        }
        if let Kind::Add(proof) = &entry.kind {
            let head = self.hash_at(proof.seen).ok_or(LogError::Proof)?;
            let message = Proven {
                scope: &self.scope,
                attempt: proof.attempt,
                identity: &self.identity,
                seen: proof.seen,
                head: &head,
                approver: &entry.signer,
                subject: &entry.subject,
            }
            .message();
            if !verify(&entry.subject, &message, &proof.signature) {
                return Err(LogError::Proof);
            }
        }

        if self.entries.is_empty() {
            self.identity = hash(&[label::IDENTITY, &framed(&self.scope), raw]);
        }
        let added = entry.kind != Kind::Remove;
        if added {
            self.active.push(entry.subject);
        } else {
            self.active.retain(|key| *key != entry.subject);
            self.removed.push(entry.subject);
        }
        self.bytes.extend_from_slice(raw);
        self.entries.push(Checked {
            end: self.bytes.len(),
            hash: hash(&[raw]),
            subject: entry.subject,
            signer: entry.signer,
            added,
        });
        Ok(())
    }

    fn append(&self, signer: &DeviceKey, kind: Kind, subject: PublicKey) -> Result<Self, LogError> {
        let entry = Entry {
            number: self.number() + 1,
            previous: self.head(),
            kind,
            subject,
            signer: signer.public(),
            signature: [0; 64],
        }
        .sign(&self.scope, signer);
        let mut next = self.clone();
        next.push(&entry.encode())?;
        Ok(next)
    }

    /// A new identity: the log with its first device. `key` is a new one; `replaces` is the log
    /// being given up, if the app has it.
    pub fn first(
        scope: &Scope,
        key: &DeviceKey,
        replaces: Option<&DeviceLog>,
    ) -> Result<Proposed, LogError> {
        if replaces.is_some_and(|old| old.has_key(&key.public())) {
            return Err(LogError::KeyUsedBefore);
        }
        Self::empty(scope)
            .append(key, Kind::First, key.public())
            .map(Proposed)
    }

    /// The log with `subject` added. Only approval does this.
    pub(crate) fn add(
        &self,
        signer: &DeviceKey,
        subject: PublicKey,
        proof: Proof,
    ) -> Result<Self, LogError> {
        self.append(signer, Kind::Add(proof), subject)
    }

    /// Remove `subject`. A device may remove itself. Once none is left, nothing more can be
    /// written.
    pub fn remove(&self, signer: &DeviceKey, subject: PublicKey) -> Result<Proposed, LogError> {
        self.append(signer, Kind::Remove, subject).map(Proposed)
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    /// All entries, as they are stored and sent.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The exact bytes of entry `number`.
    pub fn entry(&self, number: u32) -> Option<&[u8]> {
        let index = (number as usize).checked_sub(1)?;
        let end = self.entries.get(index)?.end;
        let start = index.checked_sub(1).map_or(0, |i| self.entries[i].end);
        Some(&self.bytes[start..end])
    }

    /// The number of the last entry.
    pub fn number(&self) -> u32 {
        self.entries.len() as u32
    }

    /// The hash of the last entry.
    pub fn head(&self) -> Hash {
        self.entries.last().map_or(Hash([0; 32]), |last| last.hash)
    }

    pub fn hash_at(&self, number: u32) -> Option<Hash> {
        let index = (number as usize).checked_sub(1)?;
        self.entries.get(index).map(|entry| entry.hash)
    }

    pub fn identity(&self) -> Hash {
        self.identity
    }
    /// The identity as 30 digits for two people to compare: six groups of five, each from five
    /// bytes of the identity hash. That is 99.6 bits. A server faking someone needs a second
    /// first entry with the same code, about 2^99 tries. The unevenness of each group is below
    /// one part in ten million.
    pub fn identity_code(&self) -> String {
        let (groups, _) = self.identity.0.as_chunks::<5>();
        groups
            .iter()
            .map(|chunk| {
                let value = chunk.iter().fold(0u64, |v, b| v << 8 | u64::from(*b));
                format!("{:05}", value % 100_000)
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn active_devices(&self) -> &[PublicKey] {
        &self.active
    }

    pub fn is_active(&self, key: &PublicKey) -> bool {
        self.active.contains(key)
    }

    pub fn was_removed(&self, key: &PublicKey) -> bool {
        self.removed.contains(key)
    }

    pub(crate) fn has_key(&self, key: &PublicKey) -> bool {
        self.is_active(key) || self.was_removed(key)
    }

    /// The number of the entry that added `subject`, and who signed it.
    pub(crate) fn added(&self, subject: &PublicKey) -> Option<(u32, PublicKey)> {
        self.entries
            .iter()
            .position(|e| e.added && e.subject == *subject)
            .map(|i| (i as u32 + 1, self.entries[i].signer))
    }

    pub(crate) fn standing(&self, id: &DeviceId, key: &PublicKey) -> Standing {
        let owner = || self.scope.clone();
        if *id != device_id(key) {
            Standing::Unknown
        } else if self.is_active(key) {
            Standing::Active { owner: owner() }
        } else if self.was_removed(key) {
            Standing::Revoked { owner: owner() }
        } else {
            Standing::Unknown
        }
    }

    /// What to remember about this log.
    pub(crate) fn pin(&self) -> Pinned {
        Pinned {
            identity: self.identity,
            number: self.number(),
            head: self.head(),
        }
    }

    pub(crate) fn against(&self, known: Known) -> Result<(), PinError> {
        match known {
            Known::First => Ok(()),
            Known::Pin(pin) => self.check(pin),
        }
    }

    pub(crate) fn check(&self, pin: &Pinned) -> Result<(), PinError> {
        if self.identity != pin.identity {
            return Err(PinError::OtherIdentity);
        }
        if self.number() < pin.number {
            return Err(PinError::Shorter);
        }
        if self.hash_at(pin.number) != Some(pin.head) {
            return Err(PinError::Different);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
